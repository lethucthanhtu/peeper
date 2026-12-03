//! Owner: T18. Bridge health checks and restart policy (bp §12, arch §5.3).
//!
//! One supervisor task owns one bridge process at a time: it spawns it, runs `initialize`,
//! replays stored accounts (never streams), pings it, and restarts it with exponential
//! backoff when it dies. Five crashes within ten minutes trip the breaker (`Disabled`)
//! until the user asks for a retry.

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::panic::AssertUnwindSafe;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use camdeck_core::backoff::Backoff;
use camdeck_core::error::Error;
use futures::FutureExt;
use futures::future::BoxFuture;
use secrecy::{ExposeSecret, SecretString};
use serde_json::Value;
use tokio::io::BufReader;
use tokio::sync::{broadcast, mpsc, oneshot, watch};
use tokio::task::JoinHandle;
use tokio::time::Instant;

use crate::host::manifest::Manifest;
use crate::host::rpc::{Inbound, Limits, RpcClient, default_timeout};
use crate::host::spawner::{Child, ChildHandle, Spawner};
use crate::host::stderr::{Redactor, StderrSink};
use crate::proto::methods::{
    self as m, AccountConnectParams, AccountState, AccountStateKind, CoreInfo, Empty,
    EventsSubscribeParams, InitializeParams, SecretValue,
};

/// Lifecycle of one bridge process (arch §5.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BridgeState {
    Starting,
    Running,
    Incompatible,
    Crashed,
    Backoff(Duration),
    Disabled,
}

/// Timing knobs. Production uses `Default`; tests shorten durations or fix `rand_unit`.
#[derive(Clone, Debug)]
pub struct SupervisorTuning {
    pub ping_every: Duration,
    pub ping_timeout: Duration,
    pub write_timeout: Duration,
    pub shutdown_grace: Duration,
    pub rand_unit: fn() -> f64,
    /// Extra command-line arguments for every spawn (the fake bridge's fault switches).
    pub extra_args: Vec<String>,
    /// How long [`SupervisorHandle::ready`] waits for replayed accounts to leave
    /// `CONNECTING` before it turns true anyway.
    pub ready_timeout: Duration,
}

impl Default for SupervisorTuning {
    fn default() -> Self {
        Self {
            ping_every: Duration::from_secs(10),
            ping_timeout: Duration::from_secs(10),
            write_timeout: Duration::from_secs(5),
            shutdown_grace: Duration::from_secs(3),
            rand_unit: camdeck_core::backoff::rand_unit,
            extra_args: Vec::new(),
            ready_timeout: READY_TIMEOUT,
        }
    }
}

/// Supplies the stored credentials replayed after every (re)start.
pub trait AccountReplay: Send + Sync {
    fn accounts(&self) -> Vec<(String, BTreeMap<String, SecretString>)>;
}

/// Missed pings in a row that count as a hang.
const MAX_MISSES: u32 = 3;
/// The breaker trips at this many crashes within `CRASH_WINDOW`.
const MAX_CRASHES: usize = 5;
const CRASH_WINDOW: Duration = Duration::from_secs(10 * 60);
/// Running this long resets the backoff.
const HEALTHY_AFTER: Duration = Duration::from_secs(10 * 60);
const BACKOFF_INITIAL: Duration = Duration::from_secs(1);
const BACKOFF_MAX: Duration = Duration::from_secs(5 * 60);
const BACKOFF_JITTER: f64 = 0.2;
/// How long shutdown waits for the stderr log to be flushed.
const LOG_FLUSH: Duration = Duration::from_secs(2);
/// Versions offered in `initialize`, newest first. 1.1 adds the device `audio` capability,
/// 1.2 the capability v2 flags and `settings.*`; an older bridge answers its own version
/// and simply omits the newer fields.
const PROTOCOL_VERSIONS: [&str; 4] = ["1.3", "1.2", "1.1", "1.0"];

/// Optional features offered in `initialize` (bp §4.3).
const CORE_FEATURES: [&str; 1] = [m::FEATURE_SETTINGS];
const STATE_HISTORY: usize = 64;
const NOTE_BUFFER: usize = 256;
/// Default [`SupervisorTuning::ready_timeout`]. Cloud bridges list devices only after a
/// first fetch that normally takes a few seconds.
const READY_TIMEOUT: Duration = Duration::from_secs(20);

pub struct Supervisor;

impl Supervisor {
    /// Starts supervising `manifest`'s bridge. Must be called inside a Tokio runtime. The
    /// supervisor stops on `shutdown()` or when the last handle is dropped.
    pub fn start(
        manifest: Manifest,
        data_dir: PathBuf,
        spawner: Arc<dyn Spawner>,
        accounts: Arc<dyn AccountReplay>,
        log_dir: PathBuf,
        tuning: SupervisorTuning,
    ) -> SupervisorHandle {
        let shared = Arc::new(Shared {
            state: watch::Sender::new(BridgeState::Starting),
            ready: watch::Sender::new(false),
            transitions: broadcast::channel(STATE_HISTORY).0,
            client: Mutex::new(None),
            features: Mutex::new(Vec::new()),
            notes: broadcast::channel(NOTE_BUFFER).0,
            generation: AtomicU64::new(0),
            redactor: Redactor::default(),
        });
        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
        let actor = Actor {
            manifest,
            data_dir,
            spawner,
            accounts,
            log_dir,
            tuning,
            shared: Arc::clone(&shared),
            cmd: cmd_rx,
            blocked: Arc::default(),
            backoff: Backoff::new(BACKOFF_INITIAL, BACKOFF_MAX, BACKOFF_JITTER),
            crashes: VecDeque::new(),
        };
        tokio::spawn(actor.run());
        SupervisorHandle(Arc::new(HandleInner {
            shared,
            cmd: cmd_tx,
        }))
    }
}

/// Control of one supervised bridge. Clones share the supervisor.
#[derive(Clone)]
pub struct SupervisorHandle(Arc<HandleInner>);

struct HandleInner {
    shared: Arc<Shared>,
    cmd: mpsc::UnboundedSender<Command>,
}

impl std::fmt::Debug for SupervisorHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SupervisorHandle")
            .field("state", &*self.0.shared.state.borrow())
            .field("generation", &self.generation())
            .finish_non_exhaustive()
    }
}

impl SupervisorHandle {
    /// The current state.
    pub fn state(&self) -> watch::Receiver<BridgeState> {
        self.0.shared.state.subscribe()
    }

    /// True once the running process has finished its startup: every replayed account
    /// has left `CONNECTING` (or [`SupervisorTuning::ready_timeout`] passed), so its
    /// devices are listed. False again from every (re)spawn until then.
    pub fn ready(&self) -> watch::Receiver<bool> {
        self.0.shared.ready.subscribe()
    }

    /// Every state change from now on, including short-lived ones (`Crashed`) that a
    /// `watch` receiver may skip.
    pub fn transitions(&self) -> broadcast::Receiver<BridgeState> {
        self.0.shared.transitions.subscribe()
    }

    /// The connection to the bridge, only while `Running`.
    pub fn client(&self) -> Option<Arc<RpcClient>> {
        self.0.shared.client().clone()
    }

    /// The features negotiated with the running process (bp §4.3); empty otherwise.
    pub fn features(&self) -> Vec<String> {
        self.0.shared.features().clone()
    }

    /// Whether the running process negotiated `feature`.
    pub fn has_feature(&self, feature: &str) -> bool {
        self.0.shared.features().iter().any(|f| f == feature)
    }

    /// Notifications from the bridge as `(method, params)`.
    pub fn notifications(&self) -> broadcast::Receiver<(String, Value)> {
        self.0.shared.notes.subscribe()
    }

    /// Number of processes spawned so far; changes on every restart.
    pub fn generation(&self) -> u64 {
        self.0.shared.generation.load(Ordering::SeqCst)
    }

    /// The redactor for this bridge's log; it knows every replayed secret.
    pub fn redactor(&self) -> Redactor {
        self.0.shared.redactor.clone()
    }

    /// Leaves `Disabled` or `Incompatible` and starts again; skips a pending backoff.
    pub fn retry(&self) {
        let _ = self.0.cmd.send(Command::Retry);
    }

    /// Kills the current process; it restarts through the normal crash path.
    pub fn restart(&self) {
        let _ = self.0.cmd.send(Command::Restart);
    }

    /// Asks the bridge to stop (`shutdown`, `exit`), kills it after the grace period and
    /// waits until its log is flushed. The final state is `Disabled`.
    pub async fn shutdown(&self) {
        let (tx, rx) = oneshot::channel();
        if self.0.cmd.send(Command::Shutdown(tx)).is_ok() {
            let _ = rx.await;
        }
    }
}

enum Command {
    Retry,
    Restart,
    Shutdown(oneshot::Sender<()>),
}

struct Shared {
    state: watch::Sender<BridgeState>,
    /// See [`SupervisorHandle::ready`].
    ready: watch::Sender<bool>,
    transitions: broadcast::Sender<BridgeState>,
    client: Mutex<Option<Arc<RpcClient>>>,
    features: Mutex<Vec<String>>,
    notes: broadcast::Sender<(String, Value)>,
    generation: AtomicU64,
    redactor: Redactor,
}

impl Shared {
    fn set(&self, s: BridgeState) {
        tracing::debug!(state = ?s, "bridge state");
        self.state.send_replace(s);
        let _ = self.transitions.send(s);
    }

    fn client(&self) -> std::sync::MutexGuard<'_, Option<Arc<RpcClient>>> {
        self.client.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn features(&self) -> std::sync::MutexGuard<'_, Vec<String>> {
        self.features.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The features of an `initialize` result that the core offered; anything else is dropped.
fn accepted_features(result: &Value) -> Vec<String> {
    let echoed: Vec<String> = result
        .get("features")
        .and_then(|f| serde_json::from_value(f.clone()).ok())
        .unwrap_or_default();
    m::negotiate_features(&echoed, &CORE_FEATURES)
}

/// How one process ended.
enum Outcome {
    Crashed,
    Incompatible,
    /// Shut down on request; the sender (if any) is acknowledged once everything stopped.
    Shutdown(Option<oneshot::Sender<()>>),
}

type Blocked = Arc<Mutex<HashSet<String>>>;

struct Actor {
    manifest: Manifest,
    data_dir: PathBuf,
    spawner: Arc<dyn Spawner>,
    accounts: Arc<dyn AccountReplay>,
    log_dir: PathBuf,
    tuning: SupervisorTuning,
    shared: Arc<Shared>,
    cmd: mpsc::UnboundedReceiver<Command>,
    /// Accounts that must not be replayed (bad credentials, or the bridge said so).
    blocked: Blocked,
    backoff: Backoff,
    crashes: VecDeque<Instant>,
}

impl Actor {
    async fn run(mut self) {
        loop {
            let outcome = AssertUnwindSafe(self.run_once())
                .catch_unwind()
                .await
                .unwrap_or_else(|_| {
                    tracing::error!(bridge = %self.manifest.id, "bridge supervisor panicked");
                    Outcome::Crashed
                });
            *self.shared.client() = None;
            match outcome {
                Outcome::Shutdown(ack) => return self.stopped(ack),
                Outcome::Incompatible => {
                    self.shared.set(BridgeState::Incompatible);
                    if !self.wait_for_retry().await {
                        return;
                    }
                }
                Outcome::Crashed => {
                    self.shared.set(BridgeState::Crashed);
                    let now = Instant::now();
                    self.crashes.push_back(now);
                    while self
                        .crashes
                        .front()
                        .is_some_and(|t| now.duration_since(*t) > CRASH_WINDOW)
                    {
                        self.crashes.pop_front();
                    }
                    if self.crashes.len() >= MAX_CRASHES {
                        tracing::warn!(bridge = %self.manifest.id, "bridge keeps crashing; disabled");
                        self.shared.set(BridgeState::Disabled);
                        if !self.wait_for_retry().await {
                            return;
                        }
                        continue;
                    }
                    let delay = self.backoff.next_delay((self.tuning.rand_unit)());
                    self.shared.set(BridgeState::Backoff(delay));
                    tokio::select! {
                        () = tokio::time::sleep(delay) => {}
                        cmd = self.cmd.recv() => match cmd {
                            Some(Command::Retry | Command::Restart) => {}
                            Some(Command::Shutdown(ack)) => return self.stopped(Some(ack)),
                            None => return self.stopped(None),
                        },
                    }
                }
            }
        }
    }

    fn stopped(&self, ack: Option<oneshot::Sender<()>>) {
        *self.shared.client() = None;
        self.shared.set(BridgeState::Disabled);
        if let Some(ack) = ack {
            let _ = ack.send(());
        }
    }

    /// Waits in `Disabled`/`Incompatible` for `retry()`. False when shutting down.
    async fn wait_for_retry(&mut self) -> bool {
        loop {
            match self.cmd.recv().await {
                Some(Command::Retry) => {
                    self.backoff.reset();
                    self.crashes.clear();
                    return true;
                }
                Some(Command::Restart) => {}
                Some(Command::Shutdown(ack)) => {
                    self.stopped(Some(ack));
                    return false;
                }
                None => {
                    self.stopped(None);
                    return false;
                }
            }
        }
    }

    /// Spawns, runs and tears down one bridge process.
    async fn run_once(&mut self) -> Outcome {
        // Before `Starting`, so no reader sees the new process as both running and ready.
        self.shared.ready.send_replace(false);
        self.shared.set(BridgeState::Starting);
        self.shared.generation.fetch_add(1, Ordering::SeqCst);
        let child =
            match self
                .spawner
                .spawn(&self.manifest, &self.data_dir, &self.tuning.extra_args)
            {
                Ok(c) => c,
                Err(e) => {
                    tracing::warn!(bridge = %self.manifest.id, error = %e, "bridge spawn failed");
                    return Outcome::Crashed;
                }
            };
        let Child {
            stdin,
            stdout,
            stderr,
            handle,
        } = child;
        let log = self
            .log_dir
            .join(format!("bridge-{}.log", self.manifest.id));
        let sink: JoinHandle<std::io::Result<()>> = tokio::spawn(
            StderrSink::new(log, self.shared.redactor.clone()).run(BufReader::new(stderr)),
        );
        let limits = Limits {
            write_timeout: self.tuning.write_timeout,
            ..Limits::default()
        };
        let (rpc, mut inbound) = RpcClient::start((stdout, stdin), limits);
        let rpc = Arc::new(rpc);
        let mut exit = handle.wait();

        let outcome = self.drive(&rpc, &mut inbound, &handle, &mut exit).await;
        *self.shared.client() = None;
        match outcome {
            Outcome::Shutdown(_) => {
                let polite = async {
                    let _ = rpc
                        .call::<_, Value>(m::SHUTDOWN, Empty {}, self.tuning.shutdown_grace)
                        .await;
                    let _ = rpc.notify(m::EXIT, Empty {});
                    (&mut exit).await
                };
                if tokio::time::timeout(self.tuning.shutdown_grace, polite)
                    .await
                    .is_err()
                {
                    tracing::warn!(bridge = %self.manifest.id, "bridge ignored shutdown; killing");
                    handle.kill();
                }
                drop(rpc);
                drop(inbound);
                // The pipes close with the process; let the sink write its last marker.
                let _ = tokio::time::timeout(LOG_FLUSH, sink).await;
            }
            Outcome::Crashed | Outcome::Incompatible => handle.kill(),
        }
        outcome
    }

    /// Runs one process from `initialize` until it ends or must end.
    async fn drive(
        &mut self,
        rpc: &Arc<RpcClient>,
        inbound: &mut mpsc::Receiver<Inbound>,
        handle: &ChildHandle,
        exit: &mut BoxFuture<'static, Option<i32>>,
    ) -> Outcome {
        let id = self.manifest.id.clone();
        let params = InitializeParams {
            protocol_versions: PROTOCOL_VERSIONS.map(str::to_owned).to_vec(),
            core: CoreInfo {
                name: "CamDeck".to_owned(),
                version: env!("CARGO_PKG_VERSION").to_owned(),
            },
            locale: "vi-VN".to_owned(),
            data_dir: self.data_dir.to_string_lossy().into_owned(),
            log_level: "info".to_owned(),
            features: CORE_FEATURES.map(str::to_owned).to_vec(),
        };
        self.shared.features().clear();
        let init = rpc.call::<_, Value>(m::INITIALIZE, params, default_timeout(m::INITIALIZE));
        tokio::pin!(init);
        loop {
            tokio::select! {
                res = &mut init => match res {
                    Ok(result) => {
                        *self.shared.features() = accepted_features(&result);
                        break;
                    }
                    Err(Error::Incompatible { supported }) => {
                        tracing::warn!(bridge = %id, ?supported, "bridge protocol incompatible");
                        return Outcome::Incompatible;
                    }
                    Err(e) => {
                        tracing::warn!(bridge = %id, error = %e, "bridge initialize failed");
                        return Outcome::Crashed;
                    }
                },
                ev = inbound.recv() => if !self.on_inbound(ev) {
                    return Outcome::Crashed;
                },
                code = &mut *exit => {
                    tracing::warn!(bridge = %id, ?code, "bridge exited during initialize");
                    return Outcome::Crashed;
                }
                cmd = self.cmd.recv() => if let Some(o) = command_outcome(cmd) {
                    return o;
                },
            }
        }

        let _ = rpc.notify(m::INITIALIZED, Empty {});
        *self.shared.client() = Some(Arc::clone(rpc));
        // Subscribe before replaying, so no account state is missed.
        let notes = self.shared.notes.subscribe();
        self.shared.set(BridgeState::Running);
        let since = Instant::now();
        let replay = AbortOnDrop(tokio::spawn(replay(
            Arc::clone(rpc),
            Arc::clone(&self.accounts),
            Arc::clone(&self.blocked),
            Arc::clone(&self.shared),
            notes,
            Ready {
                bridge: id.clone(),
                timeout: self.tuning.ready_timeout,
            },
        )));
        let liveness = liveness(rpc, &self.tuning);
        tokio::pin!(liveness);
        let outcome = loop {
            tokio::select! {
                ev = inbound.recv() => if !self.on_inbound(ev) {
                    break Outcome::Crashed;
                },
                code = &mut *exit => {
                    tracing::warn!(bridge = %id, ?code, "bridge exited");
                    break Outcome::Crashed;
                }
                () = &mut liveness => {
                    tracing::warn!(bridge = %id, "bridge stopped answering pings; killing");
                    handle.kill();
                    break Outcome::Crashed;
                }
                cmd = self.cmd.recv() => if let Some(o) = command_outcome(cmd) {
                    break o;
                },
            }
        };
        drop(replay);
        if since.elapsed() >= HEALTHY_AFTER {
            self.backoff.reset();
        }
        outcome
    }

    /// Handles one inbound event. False when the connection is gone.
    fn on_inbound(&self, ev: Option<Inbound>) -> bool {
        match ev {
            Some(Inbound::Notification(method, params)) => {
                if method == m::ACCOUNT_STATE {
                    self.note_account_state(&params);
                }
                let _ = self.shared.notes.send((method, params));
                true
            }
            Some(Inbound::Violation(v)) => {
                tracing::warn!(bridge = %self.manifest.id, violation = %v, "bridge protocol violation");
                true
            }
            Some(Inbound::Closed) | None => false,
        }
    }

    fn note_account_state(&self, params: &Value) {
        let Ok(s) = serde_json::from_value::<AccountState>(params.clone()) else {
            return;
        };
        let mut blocked = self.blocked.lock().unwrap_or_else(PoisonError::into_inner);
        if s.state == AccountStateKind::BadCredentials || s.block_auto_reconnect {
            blocked.insert(s.account_id);
        } else if s.state == AccountStateKind::Connected {
            blocked.remove(&s.account_id);
        }
    }
}

/// What a command means for a running process; `None` to keep going.
fn command_outcome(cmd: Option<Command>) -> Option<Outcome> {
    match cmd {
        Some(Command::Retry) => None,
        Some(Command::Restart) => Some(Outcome::Crashed),
        Some(Command::Shutdown(ack)) => Some(Outcome::Shutdown(Some(ack))),
        None => Some(Outcome::Shutdown(None)),
    }
}

/// Pings forever; returns after `MAX_MISSES` misses in a row. A miss does not count while a
/// `login.*` call is waiting (the bridge may be busy with it), and any frame from the bridge
/// since the ping was sent proves it alive.
async fn liveness(rpc: &RpcClient, tuning: &SupervisorTuning) {
    let mut misses = 0;
    loop {
        tokio::time::sleep(tuning.ping_every).await;
        let sent = Instant::now();
        match rpc
            .call::<_, Value>(m::PING, Empty {}, tuning.ping_timeout)
            .await
        {
            Ok(_) => misses = 0,
            Err(Error::Timeout) => {
                if rpc.login_outstanding() {
                    continue;
                }
                if rpc.last_inbound() > sent {
                    misses = 0;
                    continue;
                }
                misses += 1;
                tracing::debug!(misses, "bridge ping missed");
                if misses >= MAX_MISSES {
                    return;
                }
            }
            // A closed connection is noticed through `Inbound::Closed`.
            Err(_) => {}
        }
    }
}

/// What [`replay`] needs to report readiness.
struct Ready {
    bridge: String,
    timeout: Duration,
}

/// Reconnects stored accounts, skipping blocked ones, waits until they have settled and
/// marks the bridge ready (ADR-0023), then subscribes to alarms (ADR-0016) so a plain app
/// start gets live alarms and the recent history. Streams are never replayed.
async fn replay(
    rpc: Arc<RpcClient>,
    accounts: Arc<dyn AccountReplay>,
    blocked: Blocked,
    shared: Arc<Shared>,
    mut notes: broadcast::Receiver<(String, Value)>,
    ready: Ready,
) {
    let started = Instant::now();
    let mut connected = false;
    let mut pending = HashSet::new();
    for (account_id, creds) in accounts.accounts() {
        for secret in creds.values() {
            shared.redactor.add_secret(secret);
        }
        if blocked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(&account_id)
        {
            continue;
        }
        let params = AccountConnectParams {
            account_id: account_id.clone(),
            credentials: creds
                .iter()
                .map(|(k, v)| {
                    let secret = v.expose_secret().to_owned();
                    (k.clone(), SecretValue { secret })
                })
                .collect(),
        };
        match rpc
            .call::<_, Value>(
                m::ACCOUNT_CONNECT,
                params,
                default_timeout(m::ACCOUNT_CONNECT),
            )
            .await
        {
            Ok(_) => {
                connected = true;
                pending.insert(account_id);
            }
            Err(Error::Auth { .. }) => {
                blocked
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .insert(account_id);
            }
            Err(e) => {
                tracing::warn!(account = %account_id, error = %e, "account replay failed");
            }
        }
    }
    let accounts = pending.len();
    let settled = settle(&mut notes, pending, started + ready.timeout).await;
    shared.ready.send_replace(true);
    tracing::info!(
        bridge = %ready.bridge,
        accounts,
        settled,
        waited_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        "bridge ready"
    );
    if !connected {
        return;
    }
    // Best effort: a bridge without the `events` capability answers −32010.
    let params = EventsSubscribeParams {
        device_ids: Vec::new(),
        kinds: Vec::new(),
    };
    if let Err(e) = rpc
        .call::<_, Value>(
            m::EVENTS_SUBSCRIBE,
            params,
            default_timeout(m::EVENTS_SUBSCRIBE),
        )
        .await
    {
        tracing::debug!(error = %e, "events.subscribe after replay failed");
    }
}

/// Waits until every account in `pending` reports a state other than `CONNECTING`, or
/// until `deadline`. True if they all settled in time.
async fn settle(
    notes: &mut broadcast::Receiver<(String, Value)>,
    mut pending: HashSet<String>,
    deadline: Instant,
) -> bool {
    while !pending.is_empty() {
        let note = match tokio::time::timeout_at(deadline, notes.recv()).await {
            Err(_) => return false,
            Ok(Ok(note)) => note,
            // Missed notes cannot be recovered; stop waiting rather than wait in vain.
            Ok(Err(broadcast::error::RecvError::Lagged(_))) => return false,
            Ok(Err(broadcast::error::RecvError::Closed)) => return false,
        };
        let (method, params) = note;
        if method != m::ACCOUNT_STATE {
            continue;
        }
        if let Ok(s) = serde_json::from_value::<AccountState>(params)
            && s.state != AccountStateKind::Connecting
        {
            pending.remove(&s.account_id);
        }
    }
    true
}

struct AbortOnDrop(JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::atomic::AtomicBool;

    use serde_json::json;
    use tokio::io::{DuplexStream, WriteHalf, duplex, split};

    use super::*;
    use crate::host::manifest::ProtocolRange;
    use crate::host::spawner::ChildControl;
    use crate::proto::codes;
    use crate::proto::framing::{read_frame, write_frame};
    use crate::proto::message::{Message, RpcError};

    /// How the scripted bridge behaves; each new process gets the spawner's current copy.
    #[derive(Clone)]
    struct Script {
        /// `None`: never answer `initialize`. `Some(Err(code))`: answer with that error.
        init: Option<Result<(), i32>>,
        answer_pings: bool,
        /// Exit with code 3 this long after `initialize` was answered.
        exit_after: Option<Duration>,
        /// Send a notification this often.
        chatter_every: Option<Duration>,
        /// `account.connect` for these accounts reports `BAD_CREDENTIALS`.
        bad_accounts: Vec<String>,
        /// `account.connect` reports `CONNECTING`, then `CONNECTED` this much later (like
        /// the real cloud bridges).
        connect_delay: Option<Duration>,
        ignore_exit: bool,
    }

    impl Default for Script {
        fn default() -> Self {
            Self {
                init: Some(Ok(())),
                answer_pings: true,
                exit_after: None,
                chatter_every: None,
                bad_accounts: Vec::new(),
                connect_delay: None,
                ignore_exit: false,
            }
        }
    }

    /// One fake process: its exit code and what it received.
    struct Proc {
        exit: watch::Sender<Option<i32>>,
        killed: AtomicBool,
        seen: Mutex<Vec<(String, Value)>>,
    }

    impl Proc {
        fn crash(&self) {
            self.exit.send_if_modified(|c| c.replace(3).is_none());
        }

        fn methods(&self) -> Vec<String> {
            self.seen
                .lock()
                .unwrap()
                .iter()
                .map(|(m, _)| m.clone())
                .collect()
        }

        fn killed(&self) -> bool {
            self.killed.load(Ordering::SeqCst)
        }
    }

    struct Control(Arc<Proc>);

    impl ChildControl for Control {
        fn kill(&self) {
            self.0.killed.store(true, Ordering::SeqCst);
            self.0.exit.send_if_modified(|c| c.replace(1).is_none());
        }

        fn wait(&self) -> BoxFuture<'static, Option<i32>> {
            let mut rx = self.0.exit.subscribe();
            async move { *rx.wait_for(Option::is_some).await.ok()? }.boxed()
        }

        fn pid(&self) -> u32 {
            1
        }
    }

    struct FakeSpawner {
        script: Mutex<Script>,
        procs: Mutex<Vec<Arc<Proc>>>,
    }

    impl FakeSpawner {
        fn set_script(&self, script: Script) {
            *self.script.lock().unwrap() = script;
        }

        fn spawned(&self) -> usize {
            self.procs.lock().unwrap().len()
        }

        fn proc(&self, i: usize) -> Arc<Proc> {
            Arc::clone(&self.procs.lock().unwrap()[i])
        }
    }

    impl Spawner for FakeSpawner {
        fn spawn(&self, _m: &Manifest, _d: &Path, _a: &[String]) -> std::io::Result<Child> {
            let (ours, theirs) = duplex(1 << 16);
            let (r, w) = split(ours);
            let proc = Arc::new(Proc {
                exit: watch::Sender::new(None),
                killed: AtomicBool::new(false),
                seen: Mutex::default(),
            });
            self.procs.lock().unwrap().push(Arc::clone(&proc));
            let script = self.script.lock().unwrap().clone();
            tokio::spawn(serve(theirs, Arc::clone(&proc), script));
            Ok(Child {
                stdin: Box::new(w),
                stdout: Box::new(r),
                stderr: Box::new(tokio::io::empty()),
                handle: ChildHandle::new(Control(proc)),
            })
        }
    }

    struct Peer(WriteHalf<DuplexStream>);

    impl Peer {
        async fn send(&mut self, msg: Message) {
            let _ = write_frame(&mut self.0, &msg.to_vec()).await;
        }

        async fn note(&mut self, method: &str, params: Value) {
            let params = Some(params);
            let method = method.to_owned();
            self.send(Message::Notification { method, params }).await;
        }
    }

    /// The scripted bridge. Returns, closing its pipes, when the process "exits".
    async fn serve(io: DuplexStream, proc: Arc<Proc>, script: Script) {
        let (r, w) = split(io);
        let mut r = BufReader::new(r);
        let mut peer = Peer(w);
        let mut exit = proc.exit.subscribe();
        let far = Instant::now() + Duration::from_secs(1 << 30);
        let mut exit_at = far;
        let mut chatter_at = far;
        let mut connecting: VecDeque<(Instant, String)> = VecDeque::new();
        loop {
            let connect_at = connecting.front().map_or(far, |(at, _)| *at);
            tokio::select! {
                () = async { let _ = exit.wait_for(Option::is_some).await; } => return,
                () = tokio::time::sleep_until(exit_at) => {
                    proc.crash();
                    return;
                }
                () = tokio::time::sleep_until(connect_at) => {
                    if let Some((_, acc)) = connecting.pop_front() {
                        let note = json!({"accountId": acc, "state": "CONNECTED"});
                        peer.note(m::ACCOUNT_STATE, note).await;
                    }
                }
                () = tokio::time::sleep_until(chatter_at) => {
                    peer.note("$/log", json!({"msg": "hi"})).await;
                    chatter_at = Instant::now() + script.chatter_every.unwrap();
                }
                frame = read_frame(&mut r) => {
                    let Ok(Some(frame)) = frame else { return };
                    let (id, method, params) = match Message::parse(&frame).unwrap() {
                        Message::Request { id, method, params } => (Some(id), method, params),
                        Message::Notification { method, params } => (None, method, params),
                        _ => continue,
                    };
                    let params = params.unwrap_or(Value::Null);
                    proc.seen.lock().unwrap().push((method.clone(), params.clone()));
                    match (method.as_str(), id) {
                        (m::EXIT, None) if !script.ignore_exit => {
                            proc.exit.send_if_modified(|c| c.replace(0).is_none());
                            return;
                        }
                        (m::INITIALIZE, Some(id)) => match script.init {
                            None => {}
                            Some(Ok(())) => {
                                let result = json!({
                                    "protocolVersion": "1.0",
                                    "bridge": {"id": "fake", "name": "F", "version": "1.0.0"},
                                    "capabilities": {},
                                    "features": ["settings", "not-offered"]
                                });
                                peer.send(Message::Response { id, result }).await;
                                if let Some(d) = script.exit_after {
                                    exit_at = Instant::now() + d;
                                }
                                if let Some(d) = script.chatter_every {
                                    chatter_at = Instant::now() + d;
                                }
                            }
                            Some(Err(code)) => {
                                let mut error = RpcError::new(code, "incompatible");
                                error.data = Some(json!({"supported": ["9.0"]}));
                                peer.send(Message::ErrorResponse { id, error }).await;
                            }
                        },
                        (m::PING, Some(_)) if !script.answer_pings => {}
                        (m::LOGIN_START, Some(_)) => {}
                        (m::ACCOUNT_CONNECT, Some(id)) => {
                            let acc = params["accountId"].as_str().unwrap_or_default().to_owned();
                            peer.send(Message::Response { id, result: json!({}) }).await;
                            let state = if script.bad_accounts.contains(&acc) {
                                "BAD_CREDENTIALS"
                            } else if let Some(d) = script.connect_delay {
                                connecting.push_back((Instant::now() + d, acc.clone()));
                                "CONNECTING"
                            } else {
                                "CONNECTED"
                            };
                            let note = json!({"accountId": acc, "state": state});
                            peer.note(m::ACCOUNT_STATE, note).await;
                        }
                        (_, Some(id)) => {
                            peer.send(Message::Response { id, result: json!({}) }).await;
                        }
                        (_, None) => {}
                    }
                }
            }
        }
    }

    struct Accounts(Vec<(String, BTreeMap<String, SecretString>)>);

    impl AccountReplay for Accounts {
        fn accounts(&self) -> Vec<(String, BTreeMap<String, SecretString>)> {
            self.0.clone()
        }
    }

    fn account(id: &str, token: &str) -> (String, BTreeMap<String, SecretString>) {
        let mut c = BTreeMap::new();
        c.insert("token".to_owned(), SecretString::from(token.to_owned()));
        (id.to_owned(), c)
    }

    fn manifest() -> Manifest {
        Manifest {
            id: "fake".into(),
            name: "Fake".into(),
            version: "1.0.0".into(),
            protocol: ProtocolRange {
                min: "1.0".into(),
                max: "1.0".into(),
            },
            exec: "camdeck-bridge-fake.exe".into(),
            brands: vec!["Fake".into()],
            memory_limit_mb: Some(128),
            display_name: "Fake".into(),
            i18n_key: None,
            serial: None,
            login: crate::host::manifest::LoginKind::Password,
        }
    }

    fn no_jitter() -> f64 {
        0.5
    }

    struct Rig {
        sup: SupervisorHandle,
        spawner: Arc<FakeSpawner>,
        states: broadcast::Receiver<BridgeState>,
        notes: broadcast::Receiver<(String, Value)>,
        _dir: tempfile::TempDir,
    }

    fn rig_with(script: Script, accounts: Vec<(String, BTreeMap<String, SecretString>)>) -> Rig {
        let dir = tempfile::tempdir().unwrap();
        let spawner = Arc::new(FakeSpawner {
            script: Mutex::new(script),
            procs: Mutex::default(),
        });
        let tuning = SupervisorTuning {
            rand_unit: no_jitter,
            ..SupervisorTuning::default()
        };
        let sup = Supervisor::start(
            manifest(),
            dir.path().join("data"),
            spawner.clone(),
            Arc::new(Accounts(accounts)),
            dir.path().join("logs"),
            tuning,
        );
        Rig {
            states: sup.transitions(),
            notes: sup.notifications(),
            sup,
            spawner,
            _dir: dir,
        }
    }

    fn rig(script: Script) -> Rig {
        rig_with(script, Vec::new())
    }

    impl Rig {
        /// Waits (in paused time) for the next state matching `want`; also returns the
        /// states passed on the way.
        async fn until(
            &mut self,
            want: impl Fn(&BridgeState) -> bool,
        ) -> (BridgeState, Vec<BridgeState>) {
            let mut passed = Vec::new();
            let wait = async {
                loop {
                    let s = self.states.recv().await.unwrap();
                    if want(&s) {
                        return s;
                    }
                    passed.push(s);
                }
            };
            let s = tokio::time::timeout(secs(3 * 3600), wait)
                .await
                .expect("state not reached");
            (s, passed)
        }

        async fn running(&mut self) {
            self.until(|s| *s == BridgeState::Running).await;
        }

        async fn crashed(&mut self) -> Vec<BridgeState> {
            self.until(|s| *s == BridgeState::Crashed).await.1
        }

        async fn backoff(&mut self) -> Duration {
            match self.until(|s| matches!(s, BridgeState::Backoff(_))).await.0 {
                BridgeState::Backoff(d) => d,
                _ => unreachable!(),
            }
        }

        /// Waits for `n` notifications with method `method`.
        async fn notes(&mut self, method: &str, n: usize) {
            let mut got = 0;
            while got < n {
                let (m, _) = self.notes.recv().await.unwrap();
                if m == method {
                    got += 1;
                }
            }
        }

        fn recent(&mut self) -> Vec<BridgeState> {
            let mut out = Vec::new();
            while let Ok(s) = self.states.try_recv() {
                out.push(s);
            }
            out
        }
    }

    fn secs(s: u64) -> Duration {
        Duration::from_secs(s)
    }

    #[tokio::test(start_paused = true)]
    async fn backoff_1_2_4_capped_5min() {
        // Runs of 150 s keep the breaker (5 crashes in 10 min) from tripping.
        let mut r = rig(Script {
            exit_after: Some(secs(150)),
            ..Script::default()
        });
        let mut delays = Vec::new();
        for _ in 0..11 {
            r.running().await;
            assert_eq!(r.crashed().await, Vec::<BridgeState>::new());
            delays.push(r.backoff().await);
        }
        let want: Vec<Duration> = [1, 2, 4, 8, 16, 32, 64, 128, 256, 300, 300]
            .into_iter()
            .map(secs)
            .collect();
        assert_eq!(delays, want);
        assert_eq!(r.spawner.spawned(), 11);
    }

    #[tokio::test(start_paused = true)]
    async fn reset_after_10min_running() {
        let mut r = rig(Script {
            exit_after: Some(secs(150)),
            ..Script::default()
        });
        for want in [1, 2, 4] {
            r.running().await;
            assert_eq!(r.backoff().await, secs(want));
        }
        r.spawner.set_script(Script {
            exit_after: Some(secs(11 * 60)),
            ..Script::default()
        });
        r.running().await;
        assert_eq!(r.backoff().await, secs(1));
    }

    #[tokio::test(start_paused = true)]
    async fn five_crashes_in_10min_disable() {
        let mut r = rig(Script {
            exit_after: Some(Duration::ZERO),
            ..Script::default()
        });
        let (_, passed) = r.until(|s| *s == BridgeState::Disabled).await;
        let crashes = passed
            .iter()
            .filter(|s| **s == BridgeState::Crashed)
            .count();
        assert_eq!(crashes, 5, "{passed:?}");
        assert_eq!(r.spawner.spawned(), 5);
        tokio::time::sleep(secs(3600)).await;
        assert_eq!(r.spawner.spawned(), 5, "a disabled bridge stays down");
        assert_eq!(*r.sup.state().borrow(), BridgeState::Disabled);

        r.spawner.set_script(Script::default());
        r.sup.retry();
        r.running().await;
        assert_eq!(r.spawner.spawned(), 6);
        assert!(r.sup.client().is_some());
    }

    #[tokio::test(start_paused = true)]
    async fn three_missed_pings_kill() {
        let mut r = rig(Script {
            answer_pings: false,
            ..Script::default()
        });
        r.running().await;
        let t0 = Instant::now();
        r.crashed().await;
        let took = t0.elapsed();
        // Three rounds of a 10 s wait and a 10 s timeout.
        assert!(took >= secs(60) && took < secs(61), "{took:?}");
        assert!(r.spawner.proc(0).killed());
        assert!(r.sup.client().is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn inbound_message_resets_misses() {
        let mut r = rig(Script {
            answer_pings: false,
            chatter_every: Some(secs(7)),
            ..Script::default()
        });
        r.running().await;
        tokio::time::sleep(secs(600)).await;
        assert_eq!(r.recent(), Vec::<BridgeState>::new());
        assert_eq!(r.spawner.spawned(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn no_miss_counting_during_login() {
        let mut r = rig(Script {
            answer_pings: false,
            ..Script::default()
        });
        r.running().await;
        let client = r.sup.client().unwrap();
        let login = tokio::spawn(async move {
            client
                .call::<_, Value>(m::LOGIN_START, json!({"method": "qr"}), secs(120))
                .await
        });
        tokio::time::sleep(secs(110)).await;
        assert_eq!(r.recent(), Vec::<BridgeState>::new(), "killed during login");
        assert!(login.await.unwrap().is_err());
        // Once the login is over, misses count again.
        r.crashed().await;
        assert!(r.spawner.proc(0).killed());
    }

    #[tokio::test(start_paused = true)]
    async fn initialize_timeout_is_crash() {
        let mut r = rig(Script {
            init: None,
            ..Script::default()
        });
        let t0 = Instant::now();
        assert_eq!(
            r.crashed().await,
            [BridgeState::Starting],
            "no Running before init"
        );
        assert_eq!(t0.elapsed(), secs(10));
        assert!(r.spawner.proc(0).killed());
        assert_eq!(r.backoff().await, secs(1));
    }

    #[tokio::test(start_paused = true)]
    async fn incompatible_no_restart() {
        let mut r = rig(Script {
            init: Some(Err(codes::INCOMPATIBLE)),
            ..Script::default()
        });
        r.until(|s| *s == BridgeState::Incompatible).await;
        tokio::time::sleep(secs(3600)).await;
        assert_eq!(r.spawner.spawned(), 1);
        assert_eq!(r.recent(), Vec::<BridgeState>::new());
        assert!(r.sup.client().is_none());

        r.spawner.set_script(Script::default());
        r.sup.retry();
        r.running().await;
        assert_eq!(r.spawner.spawned(), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn replay_initialize_then_accounts_not_streams() {
        let mut r = rig_with(
            Script::default(),
            vec![
                account("acc-1", "FAKE-TOKEN"),
                account("acc-2", "FAKE-CODE-123"),
            ],
        );
        r.running().await;
        r.notes(m::ACCOUNT_STATE, 2).await;
        tokio::time::sleep(secs(1)).await;
        let p = r.spawner.proc(0);
        let order = [
            m::INITIALIZE,
            m::INITIALIZED,
            m::ACCOUNT_CONNECT,
            m::ACCOUNT_CONNECT,
            m::EVENTS_SUBSCRIBE,
        ];
        assert_eq!(p.methods(), order);
        let seen = p.seen.lock().unwrap().clone();
        assert_eq!(
            seen[0].1["protocolVersions"],
            json!(["1.3", "1.2", "1.1", "1.0"])
        );
        assert_eq!(seen[0].1["features"], json!(["settings"]));
        assert_eq!(
            r.sup.features(),
            ["settings"],
            "a feature not offered is dropped"
        );
        assert!(r.sup.has_feature(m::FEATURE_SETTINGS));
        assert_eq!(
            seen[2].1,
            json!({"accountId": "acc-1", "credentials": {"token": {"secret": "FAKE-TOKEN"}}})
        );
        assert_eq!(seen[3].1["accountId"], "acc-2");
        assert_eq!(
            seen[4].1,
            json!({"deviceIds": [], "kinds": []}),
            "every device and kind"
        );
        let line = r.sup.redactor().redact("a FAKE-TOKEN b FAKE-CODE-123");
        assert!(
            !line.contains("FAKE-TOKEN") && !line.contains("FAKE-CODE-123"),
            "{line}"
        );

        // A restart replays the same, and never a stream.
        let generation = r.sup.generation();
        p.crash();
        r.running().await;
        r.notes(m::ACCOUNT_STATE, 2).await;
        tokio::time::sleep(secs(1)).await;
        assert_eq!(r.spawner.proc(1).methods(), order);
        assert_eq!(r.sup.generation(), generation + 1);
    }

    /// Waits (in paused time) until `ready` equals `want`; returns how long that took.
    async fn ready_within(rx: &mut watch::Receiver<bool>, want: bool) -> Duration {
        let t0 = Instant::now();
        tokio::time::timeout(secs(3600), rx.wait_for(|r| *r == want))
            .await
            .expect("ready flag reached")
            .unwrap();
        t0.elapsed()
    }

    /// ADR-0023: `ready` turns true only once every replayed account has left
    /// `CONNECTING`, so tiles do not open against an empty device list.
    #[tokio::test(start_paused = true)]
    async fn ready_waits_for_replayed_accounts_to_connect() {
        let mut r = rig_with(
            Script {
                connect_delay: Some(secs(5)),
                ..Script::default()
            },
            vec![
                account("acc-1", "FAKE-TOKEN"),
                account("acc-2", "FAKE-CODE-123"),
            ],
        );
        let mut ready = r.sup.ready();
        r.running().await;
        assert!(!*ready.borrow(), "running is not ready yet");
        let waited = ready_within(&mut ready, true).await;
        assert!(
            waited >= secs(4) && waited <= secs(6),
            "ready after the accounts connected, not before: {waited:?}"
        );

        // A restart is not ready again until its accounts connect.
        r.spawner.proc(0).crash();
        ready_within(&mut ready, false).await;
        r.running().await;
        assert!(!*ready.borrow());
        ready_within(&mut ready, true).await;
    }

    #[tokio::test(start_paused = true)]
    async fn ready_at_once_without_accounts() {
        let mut r = rig(Script::default());
        let mut ready = r.sup.ready();
        r.running().await;
        assert!(ready_within(&mut ready, true).await < secs(1));
    }

    #[tokio::test(start_paused = true)]
    async fn ready_after_timeout_when_an_account_never_connects() {
        let mut r = rig_with(
            Script {
                connect_delay: Some(secs(3600 * 24)),
                ..Script::default()
            },
            vec![account("acc-1", "FAKE-TOKEN")],
        );
        let mut ready = r.sup.ready();
        r.running().await;
        let waited = ready_within(&mut ready, true).await;
        assert!(
            waited >= READY_TIMEOUT - secs(1) && waited <= READY_TIMEOUT + secs(1),
            "{waited:?}"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn ready_when_an_account_has_bad_credentials() {
        let mut r = rig_with(
            Script {
                bad_accounts: vec!["acc-1".into()],
                ..Script::default()
            },
            vec![account("acc-1", "FAKE-TOKEN")],
        );
        let mut ready = r.sup.ready();
        r.running().await;
        assert!(ready_within(&mut ready, true).await < secs(1));
    }

    #[tokio::test(start_paused = true)]
    async fn bad_credentials_not_replayed() {
        let mut r = rig_with(
            Script {
                bad_accounts: vec!["acc-1".into()],
                ..Script::default()
            },
            vec![
                account("acc-1", "FAKE-TOKEN"),
                account("acc-2", "FAKE-CODE-123"),
            ],
        );
        r.running().await;
        r.notes(m::ACCOUNT_STATE, 2).await;
        r.spawner.proc(0).crash();
        r.running().await;
        r.notes(m::ACCOUNT_STATE, 1).await;
        tokio::time::sleep(secs(1)).await;
        let p = r.spawner.proc(1);
        assert_eq!(
            p.methods(),
            [
                m::INITIALIZE,
                m::INITIALIZED,
                m::ACCOUNT_CONNECT,
                m::EVENTS_SUBSCRIBE
            ]
        );
        assert_eq!(p.seen.lock().unwrap()[2].1["accountId"], "acc-2");
    }

    #[tokio::test(start_paused = true)]
    async fn restart_goes_through_backoff() {
        let mut r = rig(Script::default());
        r.running().await;
        r.sup.restart();
        assert_eq!(r.crashed().await, Vec::<BridgeState>::new());
        assert!(r.spawner.proc(0).killed());
        assert_eq!(r.backoff().await, secs(1));
        r.running().await;
        assert_eq!(r.spawner.spawned(), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn shutdown_kills_after_3s() {
        let mut r = rig(Script {
            ignore_exit: true,
            ..Script::default()
        });
        r.running().await;
        let t0 = Instant::now();
        r.sup.shutdown().await;
        assert_eq!(t0.elapsed(), secs(3));
        let p = r.spawner.proc(0);
        assert_eq!(
            p.methods(),
            [m::INITIALIZE, m::INITIALIZED, m::SHUTDOWN, m::EXIT]
        );
        assert!(p.killed());
        assert!(r.sup.client().is_none());
        assert_eq!(*r.sup.state().borrow(), BridgeState::Disabled);
        tokio::time::sleep(secs(3600)).await;
        assert_eq!(r.spawner.spawned(), 1, "no restart after shutdown");
    }

    #[tokio::test(start_paused = true)]
    async fn clean_shutdown_does_not_kill() {
        let mut r = rig(Script::default());
        r.running().await;
        let t0 = Instant::now();
        r.sup.shutdown().await;
        assert!(t0.elapsed() < secs(1));
        assert!(!r.spawner.proc(0).killed());
    }
}
