//! Peeper's side of MCP over HTTP (ADR-0047): the token and the supervisor of `peeper-mcp --http`.
//!
//! The HTTP server is not part of `peeper.exe`. While "Allow AI agents" and "Allow AI apps to
//! connect over HTTP" are both on, [`HttpHost`] keeps one `peeper-mcp.exe --http` process running
//! inside a Windows Job Object (a [`Spawner`]), so closing or killing Peeper ends it. The token is
//! handed over as one line on its stdin, never as an argument or a variable, and lives only in the
//! Credential Manager ([`SecretStore`]) and in memory.
//!
//! A crash restarts the process on the retry schedule; five crashes within ten minutes stop it
//! (`Failed`) until a switch is toggled. Exit code 3 (port busy) and 2 (bad start) are not
//! retried: the panel tells the user, who can pick another port.

use std::collections::VecDeque;
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use camdeck_bridge::host::manifest::{LoginKind, Manifest, ProtocolRange};
use camdeck_bridge::host::spawner::{Child, Spawner};
use camdeck_core::backoff::{Backoff, RETRY_STEPS};
use camdeck_core::frame::RepaintFn;
use camdeck_core::ids::CredentialRef;
use camdeck_core::secret::{SecretError, SecretStore};
use camdeck_core::sync::lock;
use secrecy::{ExposeSecret as _, SecretString};
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::task::JoinHandle;

/// Credential Manager entry of the token: `camdeck/mcp/http-token`.
pub const TOKEN_REF: &str = "mcp/http-token";
/// The ports Peeper picks from (the dynamic range).
pub const FIRST_PORT: u16 = 49152;
const PORT_COUNT: u32 = 65536 - FIRST_PORT as u32;
/// Marks a token, so secret scanners can find a leak.
pub const TOKEN_PREFIX: &str = "pmcp_";
/// Five crashes within this long stop the restarts.
const CRASH_WINDOW: Duration = Duration::from_secs(10 * 60);
const MAX_CRASHES: usize = 5;
/// A run this long counts as healthy and resets the backoff.
const HEALTHY_AFTER: Duration = Duration::from_secs(10 * 60);
/// Memory cap of the helper's Job Object, in MiB.
const MEMORY_LIMIT_MB: u32 = 128;
/// Exit codes of `peeper-mcp --http` (see its `main.rs`).
const EXIT_BAD_START: i32 = 2;
const EXIT_PORT_BUSY: i32 = 3;

/// What the panel says about the HTTP server.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HttpStatus {
    /// Not wanted: a switch is off.
    #[default]
    Off,
    /// Starting, or restarting after a crash.
    Starting,
    Running,
    /// Another program holds the port; the user can pick a new one.
    PortBusy,
    /// Could not start, or crashed too often.
    Failed,
    /// The Credential Manager would not give or keep the token.
    NoToken,
}

/// A fresh token: `pmcp_` and 256 random bits as base64url.
pub fn new_token() -> Result<SecretString, SecretError> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes)
        .map_err(|_| SecretError::Unavailable("no random numbers".to_owned()))?;
    Ok(SecretString::from(format!(
        "{TOKEN_PREFIX}{}",
        URL_SAFE_NO_PAD.encode(bytes)
    )))
}

fn token_ref() -> CredentialRef {
    CredentialRef::new(TOKEN_REF)
}

/// The stored token, made on first use. A stored value that is not a token of ours is replaced.
pub fn ensure_token(store: &dyn SecretStore) -> Result<SecretString, SecretError> {
    match store.get(&token_ref()) {
        Ok(token)
            if token.expose_secret().starts_with(TOKEN_PREFIX)
                && token.expose_secret().len() >= 32 =>
        {
            Ok(token)
        }
        Ok(_) | Err(SecretError::NotFound) => regenerate_token(store),
        Err(e) => Err(e),
    }
}

/// The stored token if there is one of ours; never makes one, so a running helper and the
/// token shown or copied cannot disagree.
pub fn stored_token(store: &dyn SecretStore) -> Result<SecretString, SecretError> {
    match store.get(&token_ref()) {
        Ok(token) if token.expose_secret().starts_with(TOKEN_PREFIX) => Ok(token),
        Ok(_) => Err(SecretError::NotFound),
        Err(e) => Err(e),
    }
}

/// Replaces the stored token; the old one stops working as soon as the server is restarted.
pub fn regenerate_token(store: &dyn SecretStore) -> Result<SecretString, SecretError> {
    let token = new_token()?;
    store.set(&token_ref(), &token)?;
    Ok(token)
}

/// A random port from the dynamic range that nobody listens on right now (best effort), never
/// `not`.
pub fn random_port(not: u16) -> u16 {
    let mut pick = FIRST_PORT;
    for _ in 0..32 {
        let mut bytes = [0u8; 4];
        if getrandom::fill(&mut bytes).is_err() {
            break;
        }
        pick = FIRST_PORT + (u32::from_le_bytes(bytes) % PORT_COUNT) as u16;
        if pick != not && TcpListener::bind((Ipv4Addr::LOCALHOST, pick)).is_ok() {
            return pick;
        }
    }
    pick
}

/// Where and how the helper runs.
pub struct HostConfig {
    pub handle: tokio::runtime::Handle,
    pub spawner: Arc<dyn Spawner>,
    /// `peeper-mcp.exe`.
    pub exe: PathBuf,
    pub data_dir: PathBuf,
    /// Peeper's own pipe, which the helper relays to (it does not see `CAMDECK_HOME`).
    pub pipe: String,
    pub store: Arc<dyn SecretStore>,
    pub repaint: RepaintFn,
    /// Restart delays; tests shorten them.
    pub steps: &'static [Duration],
}

type Status = Arc<Mutex<HttpStatus>>;

struct Run {
    port: u16,
    task: JoinHandle<()>,
}

/// Keeps `peeper-mcp --http` running while wanted. [`HttpHost::sync`] is cheap to call often.
#[derive(Default)]
pub struct HttpHost {
    config: Mutex<Option<Arc<HostConfig>>>,
    run: Mutex<Option<Run>>,
    status: Status,
    generation: AtomicU64,
    /// The task that was aborted last; the next run waits for it, so the port is free again.
    stopping: Mutex<Option<JoinHandle<()>>>,
    /// The token could not be read or saved: stay stopped until the switch is turned off.
    held: AtomicBool,
}

impl HttpHost {
    /// Remembers where the helper runs. Nothing starts until [`HttpHost::sync`] wants it.
    pub fn configure(&self, config: HostConfig) {
        *lock(&self.config) = Some(Arc::new(config));
    }

    pub fn status(&self) -> HttpStatus {
        *lock(&self.status)
    }

    /// How many times the token was replaced.
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Relaxed)
    }

    /// Brings the helper in line with `want`: `Some(port)` runs it, `None` stops it and drops
    /// every connection. A helper that ended for good (port busy, failed) stays ended until the
    /// port changes or `want` goes `None` and back.
    pub fn sync(&self, want: Option<u16>) {
        let mut run = lock(&self.run);
        let Some(port) = want else {
            self.stop(&mut run);
            self.held.store(false, Ordering::Relaxed);
            self.set(HttpStatus::Off);
            return;
        };
        if self.held.load(Ordering::Relaxed) || run.as_ref().is_some_and(|r| r.port == port) {
            return;
        }
        self.stop(&mut run);
        let Some(config) = lock(&self.config).clone() else {
            return;
        };
        let Ok(token) = ensure_token(config.store.as_ref()) else {
            tracing::warn!("the MCP HTTP token could not be read or saved");
            self.held.store(true, Ordering::Relaxed);
            self.set(HttpStatus::NoToken);
            return;
        };
        self.set(HttpStatus::Starting);
        let status = self.status.clone();
        let previous = lock(&self.stopping).take();
        let task = config
            .handle
            .clone()
            .spawn(supervise(config, port, token, status, previous));
        *run = Some(Run { port, task });
    }

    /// Makes a new token and stops the helper, so the old token is dead at once. The next
    /// [`HttpHost::sync`] starts it again with the new one.
    pub fn regenerate(&self) -> Result<(), SecretError> {
        let config = lock(&self.config).clone();
        let mut run = lock(&self.run);
        self.stop(&mut run);
        let Some(config) = config else {
            return Ok(());
        };
        if let Err(e) = regenerate_token(config.store.as_ref()) {
            self.held.store(true, Ordering::Relaxed);
            self.set(HttpStatus::NoToken);
            return Err(e);
        }
        self.generation.fetch_add(1, Ordering::Relaxed);
        self.set(HttpStatus::Off);
        Ok(())
    }

    /// Aborts the running helper task and remembers it, so the next run can wait for its end.
    fn stop(&self, run: &mut Option<Run>) {
        if let Some(old) = run.take() {
            old.task.abort();
            *lock(&self.stopping) = Some(old.task);
        }
    }

    fn set(&self, status: HttpStatus) {
        let repaint = lock(&self.config).as_ref().map(|c| c.repaint.clone());
        set_status(&self.status, repaint.as_ref(), status);
    }
}

impl Drop for HttpHost {
    fn drop(&mut self) {
        if let Some(old) = lock(&self.run).take() {
            old.task.abort();
        }
    }
}

fn set_status(status: &Mutex<HttpStatus>, repaint: Option<&RepaintFn>, new: HttpStatus) {
    let changed = {
        let mut now = lock(status);
        let changed = *now != new;
        *now = new;
        changed
    };
    if changed && let Some(repaint) = repaint {
        repaint();
    }
}

fn manifest(exe: &Path) -> Manifest {
    Manifest {
        id: "peeper-mcp".to_owned(),
        name: "peeper-mcp".to_owned(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
        protocol: ProtocolRange {
            min: "1.0".to_owned(),
            max: "1.0".to_owned(),
        },
        exec: exe.to_path_buf(),
        brands: Vec::new(),
        memory_limit_mb: Some(MEMORY_LIMIT_MB),
        display_name: "peeper-mcp".to_owned(),
        i18n_key: None,
        serial: None,
        login: LoginKind::None,
    }
}

/// Aborts its task when dropped, so a late stderr line cannot change the status after a stop.
struct AbortOnDrop(JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// What ended one run of the helper.
enum Ended {
    /// Do not start it again: the port is taken, or the start was refused.
    ForGood(HttpStatus),
    Crashed,
}

/// Runs the helper once: spawn, hand over the token, wait for it to end. Dropping the future (the
/// task was aborted) drops the child's handle, whose Job Object kills the process.
async fn run_once(config: &HostConfig, port: u16, token: &SecretString, status: &Status) -> Ended {
    let args = [
        "--http".to_owned(),
        "--port".to_owned(),
        port.to_string(),
        "--pipe".to_owned(),
        config.pipe.clone(),
    ];
    let child = match config
        .spawner
        .spawn(&manifest(&config.exe), &config.data_dir, &args)
    {
        Ok(child) => child,
        Err(e) => {
            tracing::warn!(kind = ?e.kind(), "peeper-mcp --http could not be started");
            return Ended::Crashed;
        }
    };
    let Child {
        mut stdin,
        stdout,
        stderr,
        handle,
    } = child;
    let handed = async {
        stdin.write_all(token.expose_secret().as_bytes()).await?;
        stdin.write_all(b"\n").await?;
        stdin.flush().await
    }
    .await;
    if handed.is_err() {
        return Ended::Crashed;
    }
    let watcher = AbortOnDrop(tokio::spawn({
        let status = status.clone();
        let repaint = config.repaint.clone();
        async move {
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if line.contains("http listening on") {
                    set_status(&status, Some(&repaint), HttpStatus::Running);
                }
            }
        }
    }));
    let exit = handle.wait().await;
    drop(watcher);
    drop((stdin, stdout));
    match exit {
        Some(EXIT_PORT_BUSY) => Ended::ForGood(HttpStatus::PortBusy),
        Some(EXIT_BAD_START) => Ended::ForGood(HttpStatus::Failed),
        _ => Ended::Crashed,
    }
}

async fn supervise(
    config: Arc<HostConfig>,
    port: u16,
    token: SecretString,
    status: Status,
    previous: Option<JoinHandle<()>>,
) {
    if let Some(previous) = previous {
        let _ = previous.await;
    }
    let repaint = config.repaint.clone();
    let mut backoff = Backoff::stepped(config.steps, 0.0);
    let mut crashes: VecDeque<Instant> = VecDeque::new();
    loop {
        let started = Instant::now();
        match run_once(&config, port, &token, &status).await {
            Ended::ForGood(end) => {
                tracing::warn!(?end, "peeper-mcp --http ended and is not restarted");
                set_status(&status, Some(&repaint), end);
                return;
            }
            Ended::Crashed => {
                let now = Instant::now();
                if started.elapsed() >= HEALTHY_AFTER {
                    backoff.reset();
                    crashes.clear();
                }
                crashes.retain(|t| now.duration_since(*t) < CRASH_WINDOW);
                crashes.push_back(now);
                if crashes.len() >= MAX_CRASHES {
                    tracing::warn!("peeper-mcp --http crashed too often; it is not restarted");
                    set_status(&status, Some(&repaint), HttpStatus::Failed);
                    return;
                }
                set_status(&status, Some(&repaint), HttpStatus::Starting);
                tokio::time::sleep(backoff.next_delay(0.5)).await;
            }
        }
    }
}

/// The restart schedule of [`HostConfig::steps`] in production: the shared retry steps.
pub const STEPS: &[Duration] = &RETRY_STEPS;

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicUsize};

    use camdeck_bridge::host::spawner::{ChildControl, ChildHandle};
    use camdeck_core::secret::InMemorySecretStore;
    use futures::future::BoxFuture;
    use tokio::io::AsyncReadExt as _;
    use tokio::sync::oneshot;

    use super::*;

    const FAST: &[Duration] = &[Duration::from_millis(5)];

    #[derive(Clone, Default)]
    struct Probe {
        spawned: Arc<AtomicUsize>,
        killed: Arc<AtomicUsize>,
        args: Arc<Mutex<Vec<Vec<String>>>>,
        tokens: Arc<Mutex<Vec<String>>>,
        exits: Arc<Mutex<VecDeque<ExitPlan>>>,
        alive: Arc<AtomicBool>,
    }

    #[derive(Clone, Copy)]
    enum ExitPlan {
        Listen,
        Code(i32),
    }

    struct Control {
        killed: Arc<AtomicUsize>,
        alive: Arc<AtomicBool>,
        exit: Mutex<Option<oneshot::Receiver<Option<i32>>>>,
    }

    impl ChildControl for Control {
        fn kill(&self) {}

        fn wait(&self) -> BoxFuture<'static, Option<i32>> {
            let rx = lock(&self.exit).take();
            Box::pin(async move {
                match rx {
                    Some(rx) => rx.await.ok().flatten(),
                    None => None,
                }
            })
        }

        fn pid(&self) -> u32 {
            1
        }
    }

    impl Drop for Control {
        fn drop(&mut self) {
            self.killed.fetch_add(1, Ordering::SeqCst);
            self.alive.store(false, Ordering::SeqCst);
        }
    }

    impl Spawner for Probe {
        fn spawn(
            &self,
            _manifest: &Manifest,
            _data_dir: &Path,
            extra_args: &[String],
        ) -> std::io::Result<Child> {
            self.spawned.fetch_add(1, Ordering::SeqCst);
            lock(&self.args).push(extra_args.to_vec());
            self.alive.store(true, Ordering::SeqCst);
            let plan = lock(&self.exits).pop_front().unwrap_or(ExitPlan::Listen);
            let (stdin_ours, mut stdin_theirs) = tokio::io::duplex(4096);
            let (mut stderr_theirs, stderr_ours) = tokio::io::duplex(4096);
            let (stdout_theirs, stdout_ours) = tokio::io::duplex(64);
            let (exit_tx, exit_rx) = oneshot::channel();
            let tokens = self.tokens.clone();
            tokio::spawn(async move {
                let _keep = stdout_theirs;
                let mut line = Vec::new();
                let mut byte = [0u8; 1];
                while stdin_theirs.read_exact(&mut byte).await.is_ok() {
                    if byte[0] == b'\n' {
                        break;
                    }
                    line.push(byte[0]);
                }
                lock(&tokens).push(String::from_utf8_lossy(&line).into_owned());
                match plan {
                    ExitPlan::Listen => {
                        use tokio::io::AsyncWriteExt as _;
                        let _ = stderr_theirs
                            .write_all(b"peeper-mcp: http listening on 127.0.0.1:1\n")
                            .await;
                        // Runs until stdin closes, like the real helper.
                        let mut sink = Vec::new();
                        let _ = stdin_theirs.read_to_end(&mut sink).await;
                        let _ = exit_tx.send(Some(0));
                    }
                    ExitPlan::Code(code) => {
                        let _ = exit_tx.send(Some(code));
                    }
                }
            });
            Ok(Child {
                stdin: Box::new(stdin_ours),
                stdout: Box::new(stdout_ours),
                stderr: Box::new(stderr_ours),
                handle: ChildHandle::new(Control {
                    killed: self.killed.clone(),
                    alive: self.alive.clone(),
                    exit: Mutex::new(Some(exit_rx)),
                }),
            })
        }
    }

    struct Fixture {
        host: HttpHost,
        probe: Probe,
        store: Arc<InMemorySecretStore>,
    }

    fn fixture() -> Fixture {
        let probe = Probe::default();
        let store = Arc::new(InMemorySecretStore::new());
        let host = HttpHost::default();
        host.configure(HostConfig {
            handle: tokio::runtime::Handle::current(),
            spawner: Arc::new(probe.clone()),
            exe: PathBuf::from("peeper-mcp.exe"),
            data_dir: PathBuf::from("data"),
            pipe: r"\\.\pipe\peeper-mcp-0123456789abcdef".to_owned(),
            store: store.clone(),
            repaint: Arc::new(|| {}),
            steps: FAST,
        });
        Fixture { host, probe, store }
    }

    async fn until(what: &str, mut cond: impl FnMut() -> bool) {
        for _ in 0..400 {
            if cond() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("{what} did not happen");
    }

    #[test]
    fn a_token_has_the_prefix_256_random_bits_and_is_not_repeated() {
        let first = new_token().unwrap();
        let second = new_token().unwrap();
        let text = first.expose_secret();
        assert!(text.starts_with("pmcp_"));
        let body = URL_SAFE_NO_PAD.decode(&text["pmcp_".len()..]).unwrap();
        assert_eq!(body.len(), 32);
        assert_ne!(text, second.expose_secret());
    }

    #[test]
    fn the_token_is_made_once_kept_in_the_store_and_replaced_on_demand() {
        let store = InMemorySecretStore::new();
        let first = ensure_token(&store).unwrap();
        let again = ensure_token(&store).unwrap();
        assert_eq!(first.expose_secret(), again.expose_secret());
        let stored = store.get(&CredentialRef::new("mcp/http-token")).unwrap();
        assert_eq!(stored.expose_secret(), first.expose_secret());
        let new = regenerate_token(&store).unwrap();
        assert_ne!(new.expose_secret(), first.expose_secret());
        assert_eq!(
            ensure_token(&store).unwrap().expose_secret(),
            new.expose_secret()
        );
    }

    #[test]
    fn a_stored_value_that_is_not_our_token_is_replaced() {
        let store = InMemorySecretStore::new();
        store
            .set(
                &CredentialRef::new(TOKEN_REF),
                &SecretString::from("weak".to_owned()),
            )
            .unwrap();
        assert!(
            ensure_token(&store)
                .unwrap()
                .expose_secret()
                .starts_with("pmcp_")
        );
    }

    #[test]
    fn an_unavailable_store_is_an_error_not_a_weak_token() {
        let store = InMemorySecretStore::new();
        store.set_unavailable(true);
        assert!(ensure_token(&store).is_err());
    }

    #[test]
    fn random_ports_are_in_the_dynamic_range_and_differ_from_the_current_one() {
        for _ in 0..20 {
            let port = random_port(FIRST_PORT);
            assert!(port > FIRST_PORT, "{port}");
        }
    }

    #[tokio::test]
    async fn nothing_runs_until_it_is_wanted_and_stops_when_it_is_not() {
        let f = fixture();
        f.host.sync(None);
        assert_eq!(f.probe.spawned.load(Ordering::SeqCst), 0);
        assert_eq!(f.host.status(), HttpStatus::Off);

        f.host.sync(Some(50000));
        until("running", || f.host.status() == HttpStatus::Running).await;
        assert_eq!(f.probe.spawned.load(Ordering::SeqCst), 1);
        f.host.sync(Some(50000));
        assert_eq!(
            f.probe.spawned.load(Ordering::SeqCst),
            1,
            "no second process"
        );

        f.host.sync(None);
        assert_eq!(f.host.status(), HttpStatus::Off);
        until("the process was killed", || {
            f.probe.killed.load(Ordering::SeqCst) == 1
        })
        .await;
    }

    #[tokio::test]
    async fn the_helper_gets_its_port_and_pipe_as_arguments_and_the_token_only_on_stdin() {
        let f = fixture();
        f.host.sync(Some(50123));
        until("a token was written", || !lock(&f.probe.tokens).is_empty()).await;
        let args = lock(&f.probe.args)[0].clone();
        assert_eq!(
            args,
            [
                "--http",
                "--port",
                "50123",
                "--pipe",
                r"\\.\pipe\peeper-mcp-0123456789abcdef"
            ]
        );
        let token = f.store.get(&CredentialRef::new(TOKEN_REF)).unwrap();
        assert_eq!(lock(&f.probe.tokens)[0], token.expose_secret());
        for arg in &args {
            assert!(
                !arg.contains("pmcp_"),
                "the token is not on the command line"
            );
        }
    }

    #[tokio::test]
    async fn a_new_port_restarts_the_helper_on_that_port() {
        let f = fixture();
        f.host.sync(Some(50000));
        until("first", || f.probe.spawned.load(Ordering::SeqCst) == 1).await;
        f.host.sync(Some(50001));
        until("second", || f.probe.spawned.load(Ordering::SeqCst) == 2).await;
        assert_eq!(lock(&f.probe.args)[1][2], "50001");
        until("the first was killed", || {
            f.probe.killed.load(Ordering::SeqCst) >= 1
        })
        .await;
    }

    #[tokio::test]
    async fn dropping_the_host_kills_the_helper() {
        let f = fixture();
        f.host.sync(Some(50000));
        until("running", || f.host.status() == HttpStatus::Running).await;
        let probe = f.probe.clone();
        drop(f);
        until("killed with the host", || {
            !probe.alive.load(Ordering::SeqCst)
        })
        .await;
    }

    #[tokio::test]
    async fn a_crash_restarts_it_and_five_crashes_stop_it() {
        let f = fixture();
        lock(&f.probe.exits).extend([ExitPlan::Code(1)]);
        f.host.sync(Some(50000));
        until("restarted after one crash", || {
            f.probe.spawned.load(Ordering::SeqCst) == 2 && f.host.status() == HttpStatus::Running
        })
        .await;

        let g = fixture();
        lock(&g.probe.exits).extend([ExitPlan::Code(1); 10]);
        g.host.sync(Some(50000));
        until("failed", || g.host.status() == HttpStatus::Failed).await;
        assert_eq!(g.probe.spawned.load(Ordering::SeqCst), MAX_CRASHES);
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(
            g.probe.spawned.load(Ordering::SeqCst),
            MAX_CRASHES,
            "no more restarts"
        );
    }

    #[tokio::test]
    async fn a_busy_port_is_reported_and_not_retried() {
        let f = fixture();
        lock(&f.probe.exits).extend([ExitPlan::Code(3)]);
        f.host.sync(Some(50000));
        until("port busy", || f.host.status() == HttpStatus::PortBusy).await;
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(f.probe.spawned.load(Ordering::SeqCst), 1);
        f.host.sync(Some(50001));
        until("a new port is tried", || {
            f.probe.spawned.load(Ordering::SeqCst) == 2
        })
        .await;
    }

    #[tokio::test]
    async fn regenerating_stops_the_helper_and_the_next_start_uses_the_new_token() {
        let f = fixture();
        f.host.sync(Some(50000));
        until("running", || f.host.status() == HttpStatus::Running).await;
        let old = lock(&f.probe.tokens)[0].clone();
        let before = f.host.generation();
        f.host.regenerate().unwrap();
        assert_eq!(f.host.generation(), before + 1);
        until("the old helper is dead", || {
            f.probe.killed.load(Ordering::SeqCst) == 1
        })
        .await;
        f.host.sync(Some(50000));
        until("restarted", || lock(&f.probe.tokens).len() == 2).await;
        assert_eq!(
            f.probe.killed.load(Ordering::SeqCst),
            1,
            "the old helper was already gone when the new one started"
        );
        let new = lock(&f.probe.tokens)[1].clone();
        assert_ne!(old, new, "the old token is gone");
        assert!(new.starts_with("pmcp_"));
    }

    #[tokio::test]
    async fn a_failed_regenerate_does_not_bring_the_old_token_back() {
        let f = fixture();
        f.host.sync(Some(50000));
        until("running", || f.host.status() == HttpStatus::Running).await;
        f.store.set_unavailable(true);
        assert!(f.host.regenerate().is_err());
        f.host.sync(Some(50000));
        f.store.set_unavailable(false);
        f.host.sync(Some(50000));
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(f.probe.spawned.load(Ordering::SeqCst), 1, "stays stopped");
        assert_eq!(f.host.status(), HttpStatus::NoToken);
        f.host.sync(None);
        f.host.sync(Some(50000));
        until("a switch cycle starts it again", || {
            f.probe.spawned.load(Ordering::SeqCst) == 2
        })
        .await;
    }

    #[test]
    fn the_stored_token_is_read_never_made() {
        let store = InMemorySecretStore::new();
        assert!(matches!(stored_token(&store), Err(SecretError::NotFound)));
        let made = ensure_token(&store).unwrap();
        assert_eq!(
            stored_token(&store).unwrap().expose_secret(),
            made.expose_secret()
        );
    }
    #[tokio::test]
    async fn an_unavailable_secret_store_means_no_server_and_a_clear_status() {
        let f = fixture();
        f.store.set_unavailable(true);
        f.host.sync(Some(50000));
        assert_eq!(f.host.status(), HttpStatus::NoToken);
        assert_eq!(f.probe.spawned.load(Ordering::SeqCst), 0);
    }
}
