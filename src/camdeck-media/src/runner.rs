//! Per-tile session runner.
//!
//! One tokio task per tile owns the session [`Machine`], the live [`PipelineHandle`] and an
//! optional second pipeline (an `expires_at` refresh or a main/sub switch). It turns
//! pipeline events, the provider's `StreamEnded` for its own session, provider health, GPU
//! status and its own stall timer into machine [`Event`]s and executes the [`Action`]s.
//! Make-before-break: the second pipeline decodes without a slot; on its first frame it
//! takes the tile's slot and the old one lets go, so the UI's slot never changes.
//!
//! Main first: every (re)open plays the stream the tile was spawned with (its home stream,
//! main). A switch to another stream is an upgrade tried in the background while the home
//! stream plays, [`UPGRADE_TRIES`] times [`UPGRADE_PAUSE`] apart; it swaps in on its first
//! frame and the tile stays on the home stream when every try fails.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use camdeck_core::caps::{DecodeMode, StreamId};
use camdeck_core::error::{Error, MediaError};
use camdeck_core::frame::{CropRect, FrameSlot, RepaintFn, TileSize};
use camdeck_core::ids::SessionId;
use camdeck_core::secret::SecretStore;
use camdeck_core::source::SourceDescriptor;
use camdeck_core::sync::lock;
use camdeck_core::traits::{ProviderEvent, ProviderHealth, Snapshot, SourceOpener, StreamSession};
use tokio::sync::{broadcast, mpsc, oneshot, watch};
use tokio::time::{Instant, MissedTickBehavior};

use crate::audio::AudioTap;
use crate::device_manager::{DeviceManager, GpuStatus, HOUSEKEEPING_INTERVAL};
use crate::path::{CpuReason, DecodePath, DecoderInfo, Retry, TileView};
use crate::pipeline::{Pipeline, PipelineEvent, PipelineHandle};
use crate::recorder::{RecordError, RecordState, Recorder};
use crate::session::{
    Action, Event, Hint, Machine, Reason, SessionTuning, State, StateKind, default_backoff,
};
use crate::snapshot;

/// Longest wait for `SourceOpener::open` before it counts as a timeout.
pub const OPEN_TIMEOUT: Duration = Duration::from_secs(10);
/// Longest wait for the decoded-frame JPEG of a snapshot.
pub const SNAPSHOT_TIMEOUT: Duration = Duration::from_secs(10);
/// How often the runner checks for stalls (and GPU housekeeping, every
/// [`HOUSEKEEPING_INTERVAL`]).
const POLL: Duration = Duration::from_secs(1);
/// Longest wait for a provider to say whether a failed tile's camera is online.
const ONLINE_CHECK_TIMEOUT: Duration = Duration::from_secs(5);
/// How long a tile that waits as offline waits before it asks the provider again, after an
/// answer that did not settle it (no answer, or the camera missing from the list). Spread by
/// up to a quarter either way so a wall of tiles does not ask at once.
const OFFLINE_RECHECK: Duration = Duration::from_secs(60);
/// Background tries per live session for a stream other than the home stream.
pub const UPGRADE_TRIES: u32 = 3;
/// Pause between two background tries.
pub const UPGRADE_PAUSE: Duration = Duration::from_secs(3);
/// Default tile size until the UI sets one.
const DEFAULT_TARGET: TileSize = TileSize { w: 640, h: 360 };

type JpegRx = oneshot::Receiver<Result<Vec<u8>, Error>>;

/// The per-frame inputs from the UI. They travel in a `watch` channel, not the control queue:
/// only the latest value matters, so a runner that is busy (a slow open) never lets them pile up.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Ui {
    visible: bool,
    /// How many [`LiveHold`]s keep the tile awake, whatever `visible` says.
    holds: u32,
    target: TileSize,
    /// The source region to decode and whether to scale it sharp (ADR-0053).
    crop: (CropRect, bool),
}

enum Ctrl {
    Switch(Arc<dyn SourceOpener>, Option<StreamId>),
    Retry,
    Resume,
    Close,
    Snapshot(oneshot::Sender<Result<JpegRx, Error>>),
    /// Start (`Some`) or stop (`None`) recording the live stream.
    Record(Option<Arc<Recorder>>),
}

/// Starts tile runners.
pub struct TileRunner;

impl TileRunner {
    /// Spawns the runner task for one tile. Must be called inside a tokio runtime. The tile
    /// starts opening right away; its view starts on [`StreamId::Main`].
    #[allow(clippy::too_many_arguments)]
    pub fn spawn(
        opener: Arc<dyn SourceOpener>,
        store: Arc<dyn SecretStore>,
        health: watch::Receiver<ProviderHealth>,
        gpu: Option<Arc<DeviceManager>>,
        decode: DecodeMode,
        env_cpu: bool,
        events: broadcast::Receiver<ProviderEvent>,
        device_snapshot: Option<Arc<dyn Snapshot>>,
        slot: Arc<FrameSlot>,
        repaint: RepaintFn,
    ) -> TileHandle {
        Self::spawn_with_tuning(
            opener,
            store,
            health,
            gpu,
            decode,
            env_cpu,
            events,
            device_snapshot,
            slot,
            repaint,
            SessionTuning::default(),
        )
    }

    /// [`Self::spawn`] with an explicit [`SessionTuning`]; tests inject millisecond values so
    /// pause/stall/refresh timers do not need real wall-clock sleeps (ADR-U04).
    #[allow(clippy::too_many_arguments)]
    pub fn spawn_with_tuning(
        opener: Arc<dyn SourceOpener>,
        store: Arc<dyn SecretStore>,
        health: watch::Receiver<ProviderHealth>,
        gpu: Option<Arc<DeviceManager>>,
        decode: DecodeMode,
        env_cpu: bool,
        events: broadcast::Receiver<ProviderEvent>,
        device_snapshot: Option<Arc<dyn Snapshot>>,
        slot: Arc<FrameSlot>,
        repaint: RepaintFn,
        tuning: SessionTuning,
    ) -> TileHandle {
        let (runner, handle) = Self::build(
            opener,
            store,
            health,
            gpu,
            decode,
            env_cpu,
            events,
            device_snapshot,
            slot,
            repaint,
            tuning,
        );
        tokio::spawn(runner.run());
        handle
    }

    /// Everything `spawn` does except starting the task.
    #[allow(clippy::too_many_arguments)]
    fn build(
        opener: Arc<dyn SourceOpener>,
        store: Arc<dyn SecretStore>,
        health: watch::Receiver<ProviderHealth>,
        gpu: Option<Arc<DeviceManager>>,
        decode: DecodeMode,
        env_cpu: bool,
        events: broadcast::Receiver<ProviderEvent>,
        device_snapshot: Option<Arc<dyn Snapshot>>,
        slot: Arc<FrameSlot>,
        repaint: RepaintFn,
        tuning: SessionTuning,
    ) -> (Runner, TileHandle) {
        let now = Instant::now();
        let initial = TileView {
            state: StateKind::Opening,
            path: None,
            decoder: None,
            hint: None,
            stream: StreamId::Main,
            retry: None,
        };
        let (view_tx, view) = watch::channel(initial);
        let (ctrl_tx, ctrl_rx) = mpsc::unbounded_channel();
        let (ui_tx, ui_rx) = watch::channel(Ui {
            visible: true,
            holds: 0,
            target: DEFAULT_TARGET,
            crop: (CropRect::FULL, false),
        });
        let gpu_rx = gpu.as_ref().map(|g| g.subscribe());
        let gpu_gen = gpu.as_ref().and_then(|g| g.device()).map_or(0, |(_, g)| g);
        let health_level = Level::of(&health.borrow());
        // Muted and empty: no decoder, thread or WASAPI client until the UI unmutes.
        let audio = AudioTap::wasapi();
        let runner = Runner {
            audio: Arc::clone(&audio),
            machine: Machine::new_with_tuning(default_backoff(), tuning),
            state: State::Opening {
                since: now.into_std(),
            },
            tuning,
            opener,
            store,
            health,
            health_open: true,
            health_level,
            deferred_open: false,
            gpu,
            gpu_rx,
            gpu_gen,
            decode,
            env_cpu,
            events,
            events_open: true,
            slot,
            repaint,
            target: DEFAULT_TARGET,
            crop: (CropRect::FULL, false),
            visible: true,
            cur: None,
            pending: None,
            ticks: Vec::new(),
            expires_tick: None,
            recheck_at: None,
            hint: None,
            stream: StreamId::Main,
            home_stream: StreamId::Main,
            want: None,
            view_tx,
            ctrl: ctrl_rx,
            ui: ui_rx,
            ui_open: true,
            queue: VecDeque::new(),
            deferred: VecDeque::new(),
            polls: 0,
            rec: None,
        };
        let handle = TileHandle {
            ctrl: ctrl_tx,
            ui: ui_tx,
            view,
            device_snapshot,
            rec: Mutex::new(None),
            audio,
        };
        (runner, handle)
    }
}

/// The UI's side of a tile runner. Dropping it closes the tile.
pub struct TileHandle {
    ctrl: mpsc::UnboundedSender<Ctrl>,
    ui: watch::Sender<Ui>,
    view: watch::Receiver<TileView>,
    device_snapshot: Option<Arc<dyn Snapshot>>,
    /// The tile's recording, kept here too so the UI can read its state without a round trip.
    rec: Mutex<Option<Arc<Recorder>>>,
    audio: Arc<AudioTap>,
}

impl TileHandle {
    /// The tile's state, decode path, hint and stream; updated on every change.
    pub fn state(&self) -> watch::Receiver<TileView> {
        self.view.clone()
    }

    /// The tile's audio: whether the stream has audio, mute, volume and output failure.
    pub fn audio(&self) -> &Arc<AudioTap> {
        &self.audio
    }

    pub fn set_visible(&self, visible: bool) {
        self.ui.send_if_modified(|ui| {
            let changed = ui.visible != visible;
            ui.visible = visible;
            changed
        });
    }

    /// Keeps the tile awake (decoding and handing off frames, or reopening if it had paused)
    /// while the returned [`LiveHold`] lives, even when the UI hides the tile. The UI's own
    /// visibility is kept and applies again once the last hold is released.
    pub fn hold_live(self: &Arc<Self>) -> LiveHold {
        self.ui.send_modify(|ui| ui.holds += 1);
        LiveHold(Arc::clone(self))
    }

    /// How many [`LiveHold`]s keep the tile awake now.
    pub fn holds(&self) -> u32 {
        self.ui.borrow().holds
    }

    pub fn set_target(&self, target: TileSize) {
        self.ui.send_if_modified(|ui| {
            let changed = ui.target != target;
            ui.target = target;
            changed
        });
    }

    /// Decodes only `crop` of the picture (full-frame when [`CropRect::FULL`]) and scales it
    /// with the sharper filter when `sharp` (ADR-0053). The frames carry the crop they show.
    pub fn set_crop(&self, crop: CropRect, sharp: bool) {
        self.ui.send_if_modified(|ui| {
            let changed = ui.crop != (crop, sharp);
            ui.crop = (crop, sharp);
            changed
        });
    }

    /// Switches to another stream of the same camera (main/sub), make-before-break while
    /// live. The view keeps its current [`StreamId`]; see [`Self::switch_stream_to`].
    pub fn switch_stream(&self, opener: Arc<dyn SourceOpener>) {
        let _ = self.ctrl.send(Ctrl::Switch(opener, None));
    }

    /// [`Self::switch_stream`] that also sets the view's [`StreamId`] once the switch lands.
    pub fn switch_stream_to(&self, opener: Arc<dyn SourceOpener>, stream: StreamId) {
        let _ = self.ctrl.send(Ctrl::Switch(opener, Some(stream)));
    }

    /// The user pressed Retry.
    pub fn retry(&self) {
        let _ = self.ctrl.send(Ctrl::Retry);
    }

    /// The system resumed from sleep.
    pub fn resume(&self) {
        let _ = self.ctrl.send(Ctrl::Resume);
    }

    pub fn close(&self) {
        let _ = self.ctrl.send(Ctrl::Close);
    }

    /// Saves a JPEG named for `name` and the current time in `dir`. Tries the device
    /// snapshot first; on failure logs one WARN and encodes the latest decoded frame.
    pub async fn snapshot(&self, name: &str, dir: &Path) -> Result<PathBuf, Error> {
        let bytes =
            snapshot::capture(self.device_snapshot.as_deref(), || self.frame_jpeg()).await?;
        snapshot::write_jpeg(dir, name, bytes).await
    }

    /// The same picture as [`TileHandle::snapshot`] but returned as JPEG bytes instead of a file
    /// (the MCP server hands it to an AI agent, ADR-0038).
    pub async fn snapshot_jpeg(&self) -> Result<Vec<u8>, Error> {
        snapshot::capture(self.device_snapshot.as_deref(), || self.frame_jpeg()).await
    }

    /// Starts recording the live stream to `dir` as `<name>_<date>_<time>.mp4`. Does nothing
    /// when a recording is already running. The runner stops it when the stream ends.
    pub fn start_recording(&self, name: &str, dir: &Path) -> Result<(), RecordError> {
        let mut rec = lock(&self.rec);
        if rec.as_ref().is_some_and(|r| r.is_active()) {
            return Ok(());
        }
        let r = Recorder::start(dir, name)?;
        *rec = Some(Arc::clone(&r));
        let _ = self.ctrl.send(Ctrl::Record(Some(r)));
        Ok(())
    }

    /// Starts a clip export of this tile's stream into `dir` as `name` (see
    /// [`Recorder::start_clip`]); replaces any running recording. The runner keeps it only
    /// while the stream is live, so call this once the tile is live. The caller polls the
    /// returned recorder for progress and the result, and cancels through it.
    pub fn start_clip(
        &self,
        dir: &Path,
        name: &str,
        limit: Duration,
    ) -> Result<Arc<Recorder>, RecordError> {
        let r = Recorder::start_clip(dir, name, limit)?;
        let mut rec = lock(&self.rec);
        if let Some(old) = rec.replace(Arc::clone(&r)) {
            old.stop();
        }
        let _ = self.ctrl.send(Ctrl::Record(Some(Arc::clone(&r))));
        Ok(r)
    }

    /// Stops the recording, if any; the file is finished in the background and
    /// [`TileHandle::recording`] reports the result.
    pub fn stop_recording(&self) {
        let rec = lock(&self.rec);
        if let Some(r) = rec.as_ref() {
            r.stop();
            let _ = self.ctrl.send(Ctrl::Record(None));
        }
    }

    /// Stops the recording and waits up to `timeout` for its file to be finished.
    pub fn finish_recording(&self, timeout: Duration) -> bool {
        let rec = lock(&self.rec).take();
        rec.is_none_or(|r| r.stop_and_wait(timeout))
    }

    /// When the current recording started and where it is. Once it is no longer
    /// [`RecordState::Recording`] it is reported once and then forgotten.
    pub fn recording(&self) -> Option<(std::time::Instant, RecordState)> {
        let mut rec = lock(&self.rec);
        let r = rec.as_ref()?;
        let state = r.state();
        let since = r.since();
        if state != RecordState::Recording {
            *rec = None;
        }
        Some((since, state))
    }

    /// Encodes the latest locally decoded live frame as JPEG without calling any device or
    /// cloud snapshot API (used for local previews such as PTZ preset thumbnails, ADR-0056).
    pub async fn frame_jpeg(&self) -> Result<Vec<u8>, Error> {
        let gone = || Error::Offline { device: None };
        let (tx, rx) = oneshot::channel();
        self.ctrl.send(Ctrl::Snapshot(tx)).map_err(|_| gone())?;
        let jpeg = rx.await.map_err(|_| gone())??;
        tokio::time::timeout(SNAPSHOT_TIMEOUT, jpeg)
            .await
            .map_err(|_| Error::Timeout)?
            .map_err(|_| gone())?
    }
}

/// Keeps a tile awake while it lives; see [`TileHandle::hold_live`].
pub struct LiveHold(Arc<TileHandle>);

impl Drop for LiveHold {
    fn drop(&mut self) {
        self.0
            .ui
            .send_modify(|ui| ui.holds = ui.holds.saturating_sub(1));
    }
}

/// One open session and its pipeline.
struct Session {
    pipe: PipelineHandle,
    id: SessionId,
    opener: Arc<dyn SourceOpener>,
    events: mpsc::Receiver<PipelineEvent>,
    events_open: bool,
    path: Option<DecodePath>,
    decoder: Option<DecoderInfo>,
    expires_at: Option<SystemTime>,
    frames_seen: u64,
    last_progress: Instant,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Live,
    Pending,
}

enum PendingKind {
    Refresh,
    Switch(Option<StreamId>),
}

struct Pending {
    s: Session,
    kind: PendingKind,
}

/// A stream other than the home stream that the UI asked for.
struct Want {
    opener: Arc<dyn SourceOpener>,
    stream: StreamId,
    /// Tries in the current live session.
    tries: u32,
    /// When the next try may start, after a failed one.
    next_at: Option<Instant>,
    /// Why the last try failed (secret-free, see [`Error`]'s `Display`), for the log.
    last_error: Option<String>,
}

enum Wake {
    Ctrl(Option<Ctrl>),
    /// The UI's visibility or tile size changed (`false`: the handle is gone).
    Ui(bool),
    Pipe(Role, Option<PipelineEvent>),
    Health(Level),
    Provider(Result<ProviderEvent, broadcast::error::RecvError>),
    Gpu(Option<GpuStatus>),
    Timer,
    Poll,
}

struct Runner {
    /// Shared with the [`TileHandle`]; every pipeline of this tile feeds it.
    audio: Arc<AudioTap>,
    machine: Machine,
    tuning: SessionTuning,
    state: State,
    opener: Arc<dyn SourceOpener>,
    store: Arc<dyn SecretStore>,
    health: watch::Receiver<ProviderHealth>,
    health_open: bool,
    health_level: Level,
    /// An `Open` the machine asked for while the provider was [`Level::Starting`]; it runs
    /// when the provider turns up, so a tile's first attempt meets a ready bridge.
    deferred_open: bool,
    gpu: Option<Arc<DeviceManager>>,
    gpu_rx: Option<watch::Receiver<GpuStatus>>,
    gpu_gen: u64,
    decode: DecodeMode,
    env_cpu: bool,
    events: broadcast::Receiver<ProviderEvent>,
    events_open: bool,
    slot: Arc<FrameSlot>,
    repaint: RepaintFn,
    target: TileSize,
    crop: (CropRect, bool),
    visible: bool,
    cur: Option<Session>,
    pending: Option<Pending>,
    ticks: Vec<Instant>,
    expires_tick: Option<Instant>,
    /// When a `DeviceOffline` tile asks the provider again; see [`OFFLINE_RECHECK`].
    recheck_at: Option<Instant>,
    hint: Option<Hint>,
    /// The stream playing now (shown in the view).
    stream: StreamId,
    /// The stream `opener` plays; every (re)open starts on it.
    home_stream: StreamId,
    want: Option<Want>,
    view_tx: watch::Sender<TileView>,
    ctrl: mpsc::UnboundedReceiver<Ctrl>,
    ui: watch::Receiver<Ui>,
    ui_open: bool,
    queue: VecDeque<Event>,
    /// Stream switches that arrived while a make-before-break open was in flight; applied by
    /// [`Runner::settle`] once it returns.
    deferred: VecDeque<(Arc<dyn SourceOpener>, Option<StreamId>)>,
    polls: u64,
    /// The tile's recording; attached to the live pipeline while the tile is live.
    rec: Option<Arc<Recorder>>,
}

/// Provider health as the runner acts on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Level {
    Up,
    /// Coming up: opens wait, the tile keeps showing "Connecting".
    Starting,
    Down,
}

impl Level {
    fn of(h: &ProviderHealth) -> Self {
        match h {
            ProviderHealth::Running => Level::Up,
            ProviderHealth::Starting => Level::Starting,
            ProviderHealth::Unavailable { .. }
            | ProviderHealth::Incompatible
            | ProviderHealth::Disabled => Level::Down,
        }
    }
}

async fn recv_opt(rx: Option<&mut mpsc::Receiver<PipelineEvent>>) -> Option<PipelineEvent> {
    match rx {
        Some(rx) => rx.recv().await,
        None => std::future::pending().await,
    }
}

async fn gpu_changed(rx: Option<&mut watch::Receiver<GpuStatus>>) -> Option<GpuStatus> {
    match rx {
        Some(rx) => match rx.changed().await {
            Ok(()) => Some(*rx.borrow_and_update()),
            Err(_) => None,
        },
        None => std::future::pending().await,
    }
}

async fn sleep_opt(at: Option<Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}

impl Runner {
    async fn run(mut self) {
        self.execute(Action::Open).await;
        self.settle().await;
        let mut poll = tokio::time::interval(POLL);
        poll.set_missed_tick_behavior(MissedTickBehavior::Delay);
        // A Close that arrived during the first open has already closed the tile.
        while self.state != State::Closed {
            let next = self
                .ticks
                .iter()
                .copied()
                .chain(self.expires_tick)
                .chain(self.recheck_at)
                .chain(self.upgrade_at())
                .min();
            let cur_rx = self
                .cur
                .as_mut()
                .filter(|s| s.events_open)
                .map(|s| &mut s.events);
            let pend_rx = self
                .pending
                .as_mut()
                .filter(|p| p.s.events_open)
                .map(|p| &mut p.s.events);
            let wake = tokio::select! {
                c = self.ctrl.recv() => Wake::Ctrl(c),
                r = self.ui.changed(), if self.ui_open => Wake::Ui(r.is_ok()),
                e = recv_opt(cur_rx) => Wake::Pipe(Role::Live, e),
                e = recv_opt(pend_rx) => Wake::Pipe(Role::Pending, e),
                r = self.health.changed(), if self.health_open => {
                    if r.is_err() {
                        self.health_open = false;
                    }
                    Wake::Health(Level::of(&self.health.borrow_and_update()))
                }
                e = self.events.recv(), if self.events_open => Wake::Provider(e),
                g = gpu_changed(self.gpu_rx.as_mut()) => Wake::Gpu(g),
                () = sleep_opt(next) => Wake::Timer,
                _ = poll.tick() => Wake::Poll,
            };
            if !self.on_wake(wake).await {
                break;
            }
            self.settle().await;
        }
        self.close_all();
        self.publish();
    }

    /// Returns `false` when the tile is done.
    async fn on_wake(&mut self, wake: Wake) -> bool {
        let now = Instant::now();
        match wake {
            Wake::Ctrl(None) | Wake::Ctrl(Some(Ctrl::Close)) => {
                self.queue.push_back(Event::Close);
            }
            Wake::Ctrl(Some(c)) => self.on_ctrl(c).await,
            Wake::Ui(open) => {
                self.ui_open = open;
                self.apply_ui();
            }
            Wake::Pipe(role, e) => self.on_pipe(role, e).await,
            Wake::Health(level) => self.on_health(level).await,
            Wake::Provider(Ok(ProviderEvent::StreamEnded(id, why))) => {
                if self.cur.as_ref().is_some_and(|s| s.id == id) {
                    tracing::debug!(?why, "provider ended the tile's session");
                    self.queue
                        .push_back(Event::StreamEnded(Reason::of_end(why)));
                } else if self.pending.as_ref().is_some_and(|p| p.s.id == id) {
                    self.pending_failed(Error::Offline { device: None });
                }
            }
            Wake::Provider(Ok(ProviderEvent::StreamAuthFailed(id))) => {
                if self.cur.as_ref().is_some_and(|s| s.id == id) {
                    tracing::debug!("provider reported stream encryption key failure");
                    self.queue
                        .push_back(Event::MediaError(MediaError::EncryptionKey));
                } else if self.pending.as_ref().is_some_and(|p| p.s.id == id) {
                    self.pending_failed(Error::Media(MediaError::EncryptionKey));
                }
            }
            Wake::Provider(Ok(ProviderEvent::DevicesChanged | ProviderEvent::DeviceUpdated(_))) => {
                self.on_devices_changed().await;
            }
            Wake::Provider(Ok(_)) => {}
            Wake::Provider(Err(broadcast::error::RecvError::Lagged(n))) => {
                tracing::debug!(skipped = n, "provider events lagged");
            }
            Wake::Provider(Err(broadcast::error::RecvError::Closed)) => {
                self.events_open = false;
            }
            Wake::Gpu(None) => self.gpu_rx = None,
            Wake::Gpu(Some(status)) => self.on_gpu(status),
            Wake::Timer => {
                let before = self.ticks.len();
                self.ticks.retain(|t| *t > now);
                if self.ticks.len() != before {
                    self.queue.push_back(Event::Tick);
                }
                if self.expires_tick.is_some_and(|t| t <= now) {
                    self.expires_tick = None;
                    if matches!(self.state, State::Live { .. }) {
                        self.queue.push_back(Event::ExpiresSoon);
                    }
                }
                if self.recheck_at.is_some_and(|t| t <= now) {
                    self.recheck_at = None;
                    if self.state == State::DeviceOffline {
                        self.recheck_offline().await;
                    }
                }
            }
            Wake::Poll => self.on_poll(now),
        }
        true
    }

    /// The provider's device list changed: a tile that waits in backoff stops when its camera is
    /// now listed offline, and one that stopped for that reopens when it is listed online again.
    async fn on_devices_changed(&mut self) {
        match self.state {
            State::Reconnecting { .. } => {
                if self.listed_online().await == Some(false) {
                    self.queue.push_back(Event::DeviceOffline);
                }
            }
            State::DeviceOffline => self.recheck_offline().await,
            _ => {}
        }
    }

    /// Asks whether the camera of a `DeviceOffline` tile is listed online now. An answer that
    /// does not say (no answer, or the camera missing from the list) arms a slow re-check, so
    /// the tile does not wait for the user's Retry; a list that says offline waits for the next
    /// list change.
    async fn recheck_offline(&mut self) {
        self.recheck_at = None;
        match self.listed_online().await {
            Some(true) => self.queue.push_back(Event::DeviceOnline),
            Some(false) => {}
            None => {
                let wait = OFFLINE_RECHECK.mul_f64(0.75 + 0.5 * fastrand::f64());
                self.recheck_at = Some(Instant::now() + wait);
            }
        }
    }

    /// What the provider lists for the tile's camera, within [`ONLINE_CHECK_TIMEOUT`].
    async fn listed_online(&self) -> Option<bool> {
        tokio::time::timeout(ONLINE_CHECK_TIMEOUT, self.opener.device_online())
            .await
            .unwrap_or(None)
    }

    async fn on_health(&mut self, level: Level) {
        let was = std::mem::replace(&mut self.health_level, level);
        if was == level {
            return;
        }
        match (was, level) {
            (_, Level::Up) => {
                if std::mem::take(&mut self.deferred_open)
                    && matches!(self.state, State::Opening { .. })
                {
                    self.execute(Action::Open).await;
                } else {
                    self.queue.push_back(Event::ProviderUp);
                    // A restarted bridge may list the camera online now.
                    if self.state == State::DeviceOffline {
                        self.recheck_offline().await;
                    }
                }
            }
            // A provider that goes down while coming up fails the waiting tile like any outage.
            (Level::Up, _) | (Level::Starting, Level::Down) => {
                self.deferred_open = false;
                self.queue.push_back(Event::ProviderDown);
            }
            // Down -> Starting: still unavailable; the tile reopens once up.
            _ => {}
        }
    }

    async fn on_ctrl(&mut self, c: Ctrl) {
        match c {
            Ctrl::Switch(opener, stream) => self.switch(opener, stream).await,
            c => self.apply_ctrl(c),
        }
    }

    /// Applies the latest visibility and tile size, if either changed.
    fn apply_ui(&mut self) {
        let ui = *self.ui.borrow_and_update();
        if ui.target != self.target {
            self.target = ui.target;
            if let Some(s) = &self.cur {
                s.pipe.set_target(ui.target);
            }
            if let Some(p) = &self.pending {
                p.s.pipe.set_target(ui.target);
            }
        }
        if ui.crop != self.crop {
            self.crop = ui.crop;
            let (crop, sharp) = ui.crop;
            if let Some(s) = &self.cur {
                s.pipe.set_crop(crop, sharp);
            }
            if let Some(p) = &self.pending {
                p.s.pipe.set_crop(crop, sharp);
            }
        }
        let visible = ui.visible || ui.holds > 0;
        if visible != self.visible {
            self.visible = visible;
            if let Some(s) = &self.cur {
                s.pipe.set_visible(visible);
            }
            self.queue.push_back(if visible {
                Event::Visible
            } else {
                Event::Hidden
            });
        }
    }

    /// Everything but a stream switch is cheap and synchronous, so it is also applied in place
    /// while an open is in flight. A switch is deferred there.
    fn apply_ctrl(&mut self, c: Ctrl) {
        match c {
            Ctrl::Switch(opener, stream) => self.deferred.push_back((opener, stream)),
            Ctrl::Retry => self.queue.push_back(Event::UserRetry),
            Ctrl::Resume => {
                if let Some(g) = &self.gpu {
                    g.housekeeping();
                }
                self.queue.push_back(Event::Resume);
            }
            Ctrl::Snapshot(reply) => {
                let r = match &self.cur {
                    Some(s) => Ok(s.pipe.snapshot_jpeg(snapshot::FALLBACK_QUALITY)),
                    None => Err(Error::Offline { device: None }),
                };
                let _ = reply.send(r);
            }
            Ctrl::Close => self.queue.push_back(Event::Close),
            Ctrl::Record(rec) => {
                if let Some(old) = std::mem::replace(&mut self.rec, rec) {
                    old.stop();
                }
                self.sync_record();
            }
        }
    }

    /// Keeps the recording on the live (or recording-paused) pipeline; ends it on stream end,
    /// reconnect, close, or a recorder failure (disk full). Releases a paused stream once the
    /// recording is gone.
    fn sync_record(&mut self) {
        let keep = match (&self.rec, &self.cur) {
            (Some(rec), Some(s))
                if rec.is_active()
                    && matches!(
                        self.state,
                        State::Live { .. } | State::Refreshing { .. } | State::Paused
                    ) =>
            {
                s.pipe.set_recorder(Some(Arc::clone(rec)));
                true
            }
            (Some(rec), cur) => {
                if let Some(s) = cur {
                    s.pipe.set_recorder(None);
                }
                rec.stop();
                self.rec = None;
                false
            }
            (None, cur) => {
                if let Some(s) = cur {
                    s.pipe.set_recorder(None);
                }
                false
            }
        };
        if let Some(Action::CloseSession) = self.machine.set_keep_stream(keep, &self.state) {
            self.close_all();
        }
    }

    /// A switch to the home stream (or a new opener for it) applies now: make-before-break
    /// when another stream is playing, a restart while opening. Any other stream becomes the
    /// [`Want`] that [`Self::try_upgrade`] tries in the background.
    async fn switch(&mut self, opener: Arc<dyn SourceOpener>, stream: Option<StreamId>) {
        let stream = stream.unwrap_or_else(|| self.stream.clone());
        if matches!(
            self.pending.as_ref().map(|p| &p.kind),
            Some(PendingKind::Switch(_))
        ) && let Some(p) = self.pending.take()
        {
            close_session(p.s);
        }
        if stream != self.home_stream {
            self.want = Some(Want {
                opener,
                stream,
                tries: 0,
                next_at: None,
                last_error: None,
            });
            return;
        }
        self.want = None;
        self.opener = opener;
        let live = matches!(self.state, State::Live { .. }) && self.cur.is_some();
        if live {
            if self.stream == self.home_stream {
                return;
            }
            let opener = self.opener.clone();
            match self.open_session(&opener, true).await {
                Ok(s) => {
                    self.pending = Some(Pending {
                        s,
                        kind: PendingKind::Switch(Some(stream)),
                    });
                }
                Err(_) => tracing::debug!("stream switch failed to open; keeping the old stream"),
            }
            return;
        }
        if matches!(self.state, State::Opening { .. }) {
            self.execute(Action::Open).await;
        }
    }

    /// When the next background try is due, if one can run.
    fn upgrade_at(&self) -> Option<Instant> {
        let live = matches!(self.state, State::Live { .. }) && self.pending.is_none();
        self.want.as_ref().and_then(|w| w.next_at).filter(|_| live)
    }

    /// Starts one background try of the wanted stream while the tile is live on another.
    /// Returns whether it did anything.
    async fn try_upgrade(&mut self) -> bool {
        let ready = matches!(self.state, State::Live { .. })
            && self.cur.is_some()
            && self.pending.is_none();
        let now = Instant::now();
        let Some(w) = self.want.as_mut() else {
            return false;
        };
        if !ready
            || w.stream == self.stream
            || w.tries >= UPGRADE_TRIES
            || w.next_at.is_some_and(|t| t > now)
        {
            return false;
        }
        w.tries += 1;
        w.next_at = None;
        let (opener, stream, n) = (w.opener.clone(), w.stream.clone(), w.tries);
        tracing::debug!(attempt = n, stream = ?stream, "trying the wanted stream in the background");
        match self.open_session(&opener, true).await {
            Ok(s) => {
                self.pending = Some(Pending {
                    s,
                    kind: PendingKind::Switch(Some(stream)),
                });
            }
            Err(None) => {}
            Err(Some(Event::OpenErr(e))) => self.upgrade_failed(log_reason(&e)),
            Err(Some(_)) => self.upgrade_failed("provider down".to_owned()),
        }
        true
    }

    /// A background try failed: wait before the next one, or give up for this live session.
    /// Each failure is logged with its reason, so a stream that never comes up can be told
    /// apart (a wrong path, refused credentials, a timeout) from the log alone.
    fn upgrade_failed(&mut self, why: String) {
        if let Some(w) = self.want.as_mut() {
            tracing::info!(stream = ?w.stream, attempt = w.tries, error = %why, "wanted stream try failed");
            w.last_error = Some(why);
            if w.tries >= UPGRADE_TRIES {
                tracing::warn!(
                    stream = ?w.stream,
                    tries = w.tries,
                    error = w.last_error.as_deref().unwrap_or_default(),
                    "wanted stream failed; staying on the home stream"
                );
                w.next_at = None;
            } else {
                w.next_at = Some(Instant::now() + UPGRADE_PAUSE);
            }
        }
    }

    async fn on_pipe(&mut self, role: Role, e: Option<PipelineEvent>) {
        let Some(e) = e else {
            // The pipeline dropped its sender: it is gone.
            match role {
                Role::Live => {
                    if let Some(s) = &mut self.cur {
                        s.events_open = false;
                    }
                    self.queue.push_back(Event::StreamEnded(None));
                }
                Role::Pending => self.pending_failed(Error::Offline { device: None }),
            }
            return;
        };
        if role == Role::Pending {
            return self.on_pending_event(e);
        }
        match e {
            PipelineEvent::FirstFrame { decoder, .. } => {
                if let Some(s) = &mut self.cur {
                    s.path = Some(decoder.path());
                    s.decoder = Some(decoder);
                }
                // Only an opening session goes live on its first frame; during a refresh the
                // first frame that counts is the new session's.
                if matches!(self.state, State::Opening { .. }) {
                    self.queue.push_back(Event::FirstFrame);
                }
            }
            PipelineEvent::HwFallback(reason) => {
                if let Some(s) = &mut self.cur {
                    s.path = Some(DecodePath::Cpu);
                    s.decoder = Some(DecoderInfo::Cpu(reason));
                }
            }
            PipelineEvent::Error(m) => self.queue.push_back(Event::MediaError(m)),
            PipelineEvent::RtspStatus(code) => self
                .queue
                .push_back(Event::MediaError(MediaError::RtspStatus(code))),
            PipelineEvent::Ended => self.queue.push_back(Event::StreamEnded(None)),
        }
    }

    fn on_pending_event(&mut self, e: PipelineEvent) {
        match e {
            PipelineEvent::FirstFrame { decoder, .. } => {
                if let Some(p) = &mut self.pending {
                    p.s.path = Some(decoder.path());
                    p.s.decoder = Some(decoder);
                }
                match self.pending.as_ref().map(|p| &p.kind) {
                    Some(PendingKind::Refresh) => self.queue.push_back(Event::FirstFrame),
                    Some(PendingKind::Switch(_)) => self.commit_pending(),
                    None => {}
                }
            }
            PipelineEvent::HwFallback(reason) => {
                if let Some(p) = &mut self.pending {
                    p.s.path = Some(DecodePath::Cpu);
                    p.s.decoder = Some(DecoderInfo::Cpu(reason));
                }
            }
            PipelineEvent::Error(m) => self.pending_failed(Error::Media(m)),
            PipelineEvent::RtspStatus(code) => {
                self.pending_failed(Error::Media(MediaError::RtspStatus(code)));
            }
            PipelineEvent::Ended => self.pending_failed(Error::Offline { device: None }),
        }
    }

    /// The second pipeline failed before its first frame: the old one keeps playing.
    fn pending_failed(&mut self, e: Error) {
        match self.pending.as_ref().map(|p| &p.kind) {
            Some(PendingKind::Refresh) => self.queue.push_back(Event::OpenErr(e)),
            Some(PendingKind::Switch(_)) => {
                tracing::debug!("stream switch failed; keeping the old stream");
                if let Some(p) = self.pending.take() {
                    close_session(p.s);
                }
                self.upgrade_failed(log_reason(&e));
            }
            None => {}
        }
    }

    /// Make-before-break: the new pipeline takes the slot, then the old one lets go.
    fn commit_pending(&mut self) {
        let Some(p) = self.pending.take() else {
            return;
        };
        p.s.pipe.set_slot(Some(self.slot.clone()));
        p.s.pipe.set_visible(self.visible);
        if let Some(old) = self.cur.take() {
            old.pipe.set_slot(None);
            close_session(old);
        }
        // The new stream may carry another codec, or none.
        self.audio.reset_stream();
        // The home opener stays: a later reopen starts on the home stream again.
        if let PendingKind::Switch(Some(stream)) = p.kind {
            tracing::info!(stream = ?stream, "live stream switched");
            self.stream = stream;
            if let Some(w) = self.want.as_mut() {
                w.next_at = None;
            }
        }
        self.arm_expiry(p.s.expires_at);
        self.cur = Some(p.s);
    }

    fn on_gpu(&mut self, status: GpuStatus) {
        match status {
            GpuStatus::Lost => {
                if self.on_hw() && self.state != State::DeviceLost {
                    self.queue.push_back(Event::GpuLost);
                }
            }
            GpuStatus::Ok(generation) => {
                let previous = std::mem::replace(&mut self.gpu_gen, generation);
                if self.state == State::DeviceLost {
                    self.queue.push_back(Event::GpuRestored);
                } else if generation != previous && self.on_hw() {
                    // The watch only keeps the latest value: `Lost` and the recovered device
                    // can arrive as one change. The old device is gone either way.
                    self.queue.push_back(Event::GpuLost);
                    self.queue.push_back(Event::GpuRestored);
                }
            }
            GpuStatus::CpuFallback => {
                if self.state == State::DeviceLost {
                    if let Some(s) = &mut self.cur {
                        s.path = Some(DecodePath::Cpu);
                        s.decoder = Some(DecoderInfo::Cpu(CpuReason::DeviceLost));
                    }
                    self.queue.push_back(Event::GpuRestored);
                }
            }
        }
    }

    fn on_poll(&mut self, now: Instant) {
        self.polls = self.polls.wrapping_add(1);
        let watching = matches!(
            self.state,
            State::Opening { .. } | State::Live { .. } | State::Refreshing { .. }
        );
        let mut stalled = false;
        if let Some(s) = &mut self.cur {
            let frames = s.pipe.frames();
            if frames != s.frames_seen {
                s.frames_seen = frames;
                s.last_progress = now;
            } else if watching && now.duration_since(s.last_progress) >= self.tuning.stall {
                s.last_progress = now;
                stalled = true;
            }
        }
        if stalled {
            tracing::debug!("no new frames for the stall timeout");
            self.queue.push_back(Event::Stall);
        }
        let every = (HOUSEKEEPING_INTERVAL.as_secs() / POLL.as_secs().max(1)).max(1);
        if self.on_hw()
            && self.polls.is_multiple_of(every)
            && let Some(g) = &self.gpu
        {
            g.housekeeping();
        }
    }

    fn on_hw(&self) -> bool {
        self.cur
            .as_ref()
            .is_some_and(|s| s.path == Some(DecodePath::Hw))
    }

    /// Drains the event queue and applies deferred stream switches until both are empty, then
    /// publishes the view.
    async fn settle(&mut self) {
        loop {
            self.drain().await;
            if self.state == State::Closed {
                self.deferred.clear();
                break;
            }
            if let Some((opener, stream)) = self.deferred.pop_front() {
                self.switch(opener, stream).await;
                continue;
            }
            if !self.try_upgrade().await {
                break;
            }
        }
        self.publish();
    }

    /// Runs queued events through the machine until it settles, publishing every state.
    async fn drain(&mut self) {
        while let Some(mut ev) = self.queue.pop_front() {
            // A failure of a camera the provider lists as offline is not retried on a timer.
            let can_stop = match self.state {
                State::Opening { .. } | State::Live { .. } => true,
                State::Refreshing { .. } => !matches!(ev, Event::OpenErr(_)),
                _ => false,
            };
            if can_stop && ev.is_retryable_failure() && self.listed_online().await == Some(false) {
                ev = Event::DeviceOffline;
            }
            let now = Instant::now().into_std();
            let state = std::mem::replace(&mut self.state, State::Closed);
            let (next, actions) = self.machine.next(state, ev, now, fastrand::f64());
            self.state = next;
            for a in actions {
                self.execute(a).await;
            }
            self.publish();
        }
    }

    async fn execute(&mut self, a: Action) {
        match a {
            Action::Open => {
                if let Some(s) = self.cur.take() {
                    close_session(s);
                }
                if self.health_level == Level::Starting {
                    // Opening now would fail against a bridge whose devices are not listed
                    // yet and count toward giving up; wait for the provider instead.
                    self.deferred_open = true;
                    return;
                }
                self.deferred_open = false;
                self.expires_tick = None;
                // A (re)open plays the home stream; the wanted one is tried again once live.
                self.stream = self.home_stream.clone();
                if let Some(w) = self.want.as_mut() {
                    w.tries = 0;
                    w.next_at = None;
                }
                let opener = self.opener.clone();
                match self.open_session(&opener, false).await {
                    Ok(s) => {
                        self.arm_expiry(s.expires_at);
                        self.cur = Some(s);
                        self.queue.push_back(Event::OpenOk);
                    }
                    Err(ev) => self.queue.extend(ev),
                }
            }
            Action::CloseSession => self.close_all(),
            Action::StartRefresh => {
                if let Some(p) = self.pending.take() {
                    close_session(p.s);
                }
                // Refresh the stream that plays, not the home one.
                let opener = self
                    .cur
                    .as_ref()
                    .map_or_else(|| self.opener.clone(), |s| s.opener.clone());
                match self.open_session(&opener, true).await {
                    Ok(s) => {
                        self.pending = Some(Pending {
                            s,
                            kind: PendingKind::Refresh,
                        });
                    }
                    Err(ev) => self.queue.extend(ev),
                }
            }
            Action::CommitRefresh => self.commit_pending(),
            Action::AbortRefresh => {
                if let Some(p) = self.pending.take() {
                    close_session(p.s);
                }
            }
            Action::ScheduleTick(at) => self.ticks.push(Instant::from_std(at)),
            Action::ShowHint(h) => self.hint = Some(h),
            Action::StopDecoder => {
                if let Some(s) = &self.cur {
                    s.pipe.stop_decoder();
                }
            }
            Action::ResumeDecoder => {
                if let Some(s) = &mut self.cur {
                    s.pipe.resume_decoder(self.gpu_gen);
                    s.last_progress = Instant::now();
                }
            }
        }
    }

    /// Opens a session on `opener` and starts its pipeline. A `pending` pipeline decodes
    /// without a slot. Errors come back as the machine event to feed; `Err(None)` means the
    /// open was cancelled by a Close (already queued, ahead of the rest).
    ///
    /// The open can take [`OPEN_TIMEOUT`], so it races the control channel: Close cancels it,
    /// a stream switch to a plain (non-pending) open restarts it on the new opener, and every
    /// other message is applied in place or deferred ([`Self::apply_ctrl`]). If the open and a
    /// Close are both ready, the open wins, so the session is known and gets closed with the
    /// tile instead of being abandoned at the provider.
    async fn open_session(
        &mut self,
        opener: &Arc<dyn SourceOpener>,
        pending: bool,
    ) -> Result<Session, Option<Event>> {
        enum Step {
            Done(Result<StreamSession, Error>),
            Restart(Arc<dyn SourceOpener>),
        }
        let mut opener = opener.clone();
        let opened = loop {
            let step = {
                let open = tokio::time::timeout(OPEN_TIMEOUT, opener.open());
                tokio::pin!(open);
                loop {
                    tokio::select! {
                        biased;
                        r = &mut open => break Step::Done(r.unwrap_or(Err(Error::Timeout))),
                        r = self.ui.changed(), if self.ui_open => {
                            self.ui_open = r.is_ok();
                            self.apply_ui();
                        }
                        c = self.ctrl.recv() => match c {
                            None | Some(Ctrl::Close) => {
                                self.queue.push_front(Event::Close);
                                return Err(None);
                            }
                            Some(Ctrl::Switch(o, stream))
                                if !pending
                                    && stream.as_ref().is_none_or(|s| *s == self.home_stream) =>
                            {
                                self.opener = o.clone();
                                self.want = None;
                                break Step::Restart(o);
                            }
                            Some(c) => self.apply_ctrl(c),
                        },
                    }
                }
            };
            match step {
                Step::Done(r) => break r,
                Step::Restart(o) => {
                    opener = o;
                    self.publish();
                }
            }
        };
        let session = match opened {
            Ok(s) => s,
            Err(e) => {
                // While the provider is down an open error is a provider outage.
                return Err(Some(if Level::of(&self.health.borrow()) == Level::Up {
                    Event::OpenErr(e)
                } else {
                    Event::ProviderDown
                }));
            }
        };
        let (auth, expires_at) = match &session.source {
            SourceDescriptor::Rtsp {
                auth, expires_at, ..
            } => (auth.clone(), *expires_at),
            _ => (None, None),
        };
        let secret = match &auth {
            Some(a) => match crate::secret::resolve(self.store.clone(), a).await {
                Ok(s) => s,
                Err(e) => {
                    opener.close(&session.id).await;
                    return Err(Some(Event::OpenErr(e)));
                }
            },
            None => None,
        };
        let (tx, rx) = mpsc::channel(64);
        let pipe = Pipeline::start(
            session.source,
            secret,
            self.slot.clone(),
            self.repaint.clone(),
            self.target,
            self.decode,
            self.env_cpu,
            self.gpu.clone(),
            tx,
        );
        pipe.set_audio(Some(Arc::clone(&self.audio)));
        pipe.set_crop(self.crop.0, self.crop.1);
        if pending {
            pipe.set_slot(None);
        } else {
            pipe.set_visible(self.visible);
            self.audio.reset_stream();
        }
        Ok(Session {
            pipe,
            id: session.id,
            opener: opener.clone(),
            events: rx,
            events_open: true,
            path: None,
            decoder: None,
            expires_at,
            frames_seen: 0,
            last_progress: Instant::now(),
        })
    }

    /// ExpiresSoon fires [`SessionTuning::refresh_lead`] before `expires_at`.
    fn arm_expiry(&mut self, expires_at: Option<SystemTime>) {
        self.expires_tick = expires_at.map(|at| {
            let left = at
                .duration_since(SystemTime::now())
                .unwrap_or(Duration::ZERO);
            Instant::now() + left.saturating_sub(self.tuning.refresh_lead)
        });
    }

    fn close_all(&mut self) {
        if let Some(rec) = self.rec.take() {
            rec.stop();
        }
        if let Some(p) = self.pending.take() {
            close_session(p.s);
        }
        if let Some(s) = self.cur.take() {
            close_session(s);
        }
        self.expires_tick = None;
    }

    fn publish(&mut self) {
        self.sync_record();
        let state = self.state.kind();
        if state == StateKind::Live {
            self.hint = None;
        }
        let view = TileView {
            state,
            path: self.cur.as_ref().and_then(|s| s.path),
            decoder: self.cur.as_ref().and_then(|s| s.decoder.clone()),
            hint: self.hint,
            stream: self.stream.clone(),
            retry: match self.state {
                State::Reconnecting { attempt, next_at } => Some(Retry {
                    attempt,
                    at: next_at,
                }),
                _ => None,
            },
        };
        self.view_tx.send_if_modified(|v| {
            if *v == view {
                false
            } else {
                *v = view;
                true
            }
        });
    }
}

/// Why a try failed, for an info-level log line. [`Error`]'s `Display` carries no URL or
/// secret, but `Offline` names the device, and device ids (serials) stay out of the log.
fn log_reason(e: &Error) -> String {
    match e {
        Error::Offline { .. } => Error::Offline { device: None }.to_string(),
        e => e.to_string(),
    }
}

/// Stops the pipeline now and tells the provider in the background (best effort).
fn close_session(mut s: Session) {
    s.pipe.set_slot(None);
    s.pipe.close();
    let opener = s.opener;
    let id = s.id;
    tokio::spawn(async move { opener.close(&id).await });
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use camdeck_core::secret::InMemorySecretStore;
    use camdeck_core::traits::{BoxFuture, StreamEndReason, StreamSession};

    use super::*;

    /// A fake provider side: `open` waits for the gate (or forever) and records what happened.
    struct FakeOpener {
        gate: Option<Arc<tokio::sync::Notify>>,
        started: AtomicUsize,
        /// `open` futures dropped before they finished.
        cancelled: AtomicUsize,
        closed: Mutex<Vec<SessionId>>,
    }

    impl FakeOpener {
        fn hanging() -> Arc<Self> {
            Self::new(None)
        }

        fn gated(gate: Arc<tokio::sync::Notify>) -> Arc<Self> {
            Self::new(Some(gate))
        }

        fn new(gate: Option<Arc<tokio::sync::Notify>>) -> Arc<Self> {
            Arc::new(Self {
                gate,
                started: AtomicUsize::new(0),
                cancelled: AtomicUsize::new(0),
                closed: Mutex::new(Vec::new()),
            })
        }

        fn closed(&self) -> Vec<SessionId> {
            self.closed.lock().unwrap().clone()
        }
    }

    struct CancelGuard<'a>(Option<&'a AtomicUsize>);

    impl Drop for CancelGuard<'_> {
        fn drop(&mut self) {
            if let Some(n) = self.0 {
                n.fetch_add(1, Ordering::SeqCst);
            }
        }
    }

    impl SourceOpener for FakeOpener {
        fn open(&self) -> BoxFuture<'_, Result<StreamSession, Error>> {
            Box::pin(async move {
                self.started.fetch_add(1, Ordering::SeqCst);
                let mut guard = CancelGuard(Some(&self.cancelled));
                match &self.gate {
                    Some(g) => g.notified().await,
                    None => std::future::pending().await,
                }
                guard.0 = None;
                Ok(StreamSession {
                    id: SessionId::new("fake-session"),
                    // Http stays unsupported, so starting the pipeline has no side effects.
                    source: SourceDescriptor::Http {
                        kind: camdeck_core::caps::HttpKind::Mjpeg,
                        url: url::Url::parse("http://127.0.0.1/fake").unwrap(),
                        expires_at: None,
                    },
                })
            })
        }

        fn close<'a>(&'a self, session: &'a SessionId) -> BoxFuture<'a, ()> {
            Box::pin(async move {
                self.closed.lock().unwrap().push(session.clone());
            })
        }
    }

    /// Keeps the senders alive so the runner's health and provider-event inputs stay open.
    struct Rig {
        handle: TileHandle,
        _health: watch::Sender<ProviderHealth>,
        _events: broadcast::Sender<ProviderEvent>,
    }

    fn spawn_with(opener: Arc<dyn SourceOpener>) -> Rig {
        spawn_with_health(opener, ProviderHealth::Running)
    }

    fn spawn_with_health(opener: Arc<dyn SourceOpener>, first: ProviderHealth) -> Rig {
        let (health_tx, health) = watch::channel(first);
        let (events_tx, events) = broadcast::channel(8);
        let handle = TileRunner::spawn(
            opener,
            Arc::new(InMemorySecretStore::new()),
            health,
            None,
            DecodeMode::Cpu,
            true,
            events,
            None,
            Arc::new(FrameSlot::default()),
            Arc::new(|| {}),
        );
        Rig {
            handle,
            _health: health_tx,
            _events: events_tx,
        }
    }

    async fn wait_closed(view: &mut watch::Receiver<TileView>, within: Duration) {
        tokio::time::timeout(within, view.wait_for(|v| v.state == StateKind::Closed))
            .await
            .expect("the tile closes in time")
            .expect("the runner keeps the view open");
    }

    #[tokio::test(start_paused = true)]
    async fn a_starting_provider_defers_the_first_open_until_it_runs() {
        let opener = FakeOpener::hanging();
        let rig = spawn_with_health(opener.clone(), ProviderHealth::Starting);
        let view = rig.handle.state();
        tokio::time::sleep(Duration::from_secs(30)).await;
        assert_eq!(
            opener.started.load(Ordering::SeqCst),
            0,
            "no open while starting"
        );
        assert_eq!(view.borrow().state, StateKind::Opening, "shows Connecting");
        assert_eq!(view.borrow().hint, None);

        rig._health.send(ProviderHealth::Running).unwrap();
        tokio::time::sleep(Duration::from_millis(10)).await;
        assert_eq!(
            opener.started.load(Ordering::SeqCst),
            1,
            "one open once running"
        );
        assert_eq!(view.borrow().state, StateKind::Opening);
    }

    #[tokio::test(start_paused = true)]
    async fn a_provider_that_fails_while_starting_reopens_once_it_runs() {
        let opener = FakeOpener::hanging();
        let rig = spawn_with_health(opener.clone(), ProviderHealth::Starting);
        let view = rig.handle.state();
        tokio::time::sleep(Duration::from_millis(10)).await;

        rig._health
            .send(ProviderHealth::Unavailable {
                reason: "bridge crashed".into(),
            })
            .unwrap();
        tokio::time::sleep(Duration::from_millis(10)).await;
        assert_eq!(view.borrow().state, StateKind::ProviderUnavailable);

        // The restarted bridge is coming up again: the tile waits where it is.
        rig._health.send(ProviderHealth::Starting).unwrap();
        tokio::time::sleep(Duration::from_millis(10)).await;
        assert_eq!(view.borrow().state, StateKind::ProviderUnavailable);
        assert_eq!(opener.started.load(Ordering::SeqCst), 0);

        rig._health.send(ProviderHealth::Running).unwrap();
        tokio::time::sleep(Duration::from_millis(10)).await;
        assert_eq!(
            opener.started.load(Ordering::SeqCst),
            1,
            "reopens once running"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_running_provider_opens_at_once() {
        let opener = FakeOpener::hanging();
        let _rig = spawn_with(opener.clone());
        tokio::time::sleep(Duration::from_millis(10)).await;
        assert_eq!(opener.started.load(Ordering::SeqCst), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn close_cancels_a_hanging_open_well_before_the_open_timeout() {
        let opener = FakeOpener::hanging();
        let rig = spawn_with(opener.clone());
        let mut view = rig.handle.state();
        tokio::time::sleep(Duration::from_millis(10)).await;
        assert_eq!(opener.started.load(Ordering::SeqCst), 1);

        let t0 = Instant::now();
        rig.handle.close();
        wait_closed(&mut view, Duration::from_secs(1)).await;

        assert!(t0.elapsed() < Duration::from_secs(1));
        assert_eq!(view.borrow().state, StateKind::Closed);
        assert_eq!(opener.cancelled.load(Ordering::SeqCst), 1);
        assert!(
            opener.closed().is_empty(),
            "nothing opened, nothing to close"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn dropping_the_handle_cancels_a_hanging_open() {
        let opener = FakeOpener::hanging();
        let rig = spawn_with(opener.clone());
        let mut view = rig.handle.state();
        tokio::time::sleep(Duration::from_millis(10)).await;

        let Rig {
            handle,
            _health,
            _events,
        } = rig;
        drop(handle);
        wait_closed(&mut view, Duration::from_secs(1)).await;
        assert_eq!(opener.cancelled.load(Ordering::SeqCst), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn other_messages_during_a_hanging_open_are_kept() {
        let opener = FakeOpener::hanging();
        let rig = spawn_with(opener.clone());
        let mut view = rig.handle.state();
        tokio::time::sleep(Duration::from_millis(10)).await;

        // A snapshot request is answered at once, not after the open finishes.
        let snap = tokio::time::timeout(
            Duration::from_secs(1),
            rig.handle.snapshot("t", Path::new("unused")),
        )
        .await
        .expect("snapshot is answered while the open hangs");
        assert!(snap.is_err());

        // A switch to another stream mid-open waits: the tile opens its home stream first.
        let sub = FakeOpener::hanging();
        rig.handle.switch_stream_to(sub.clone(), StreamId::Sub);
        tokio::time::sleep(Duration::from_millis(10)).await;
        assert_eq!(opener.cancelled.load(Ordering::SeqCst), 0);
        assert_eq!(sub.started.load(Ordering::SeqCst), 0);
        assert_eq!(view.borrow().stream, StreamId::Main);

        // A new opener for the home stream restarts the open on it at once.
        let second = FakeOpener::hanging();
        rig.handle.switch_stream_to(second.clone(), StreamId::Main);
        tokio::time::sleep(Duration::from_millis(10)).await;
        assert_eq!(opener.cancelled.load(Ordering::SeqCst), 1);
        assert_eq!(second.started.load(Ordering::SeqCst), 1);
        assert_eq!(view.borrow().stream, StreamId::Main);

        rig.handle.close();
        wait_closed(&mut view, Duration::from_secs(1)).await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_session_that_opens_as_close_arrives_is_closed_not_left_live() {
        let gate = Arc::new(tokio::sync::Notify::new());
        let opener = FakeOpener::gated(gate.clone());
        let rig = spawn_with(opener.clone());
        let mut view = rig.handle.state();

        // Both are ready before the runner first runs: the open wins, Close follows.
        gate.notify_one();
        rig.handle.close();
        wait_closed(&mut view, Duration::from_secs(1)).await;

        for _ in 0..50 {
            if !opener.closed().is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(opener.closed(), vec![SessionId::new("fake-session")]);
        assert_eq!(view.borrow().state, StateKind::Closed);
    }

    /// A runner that is built but not spawned, for tests that call its methods directly. The
    /// second part keeps the health and provider-event senders alive.
    fn build_with(
        opener: Arc<dyn SourceOpener>,
    ) -> (
        Runner,
        TileHandle,
        (
            watch::Sender<ProviderHealth>,
            broadcast::Sender<ProviderEvent>,
        ),
    ) {
        let (health_tx, health) = watch::channel(ProviderHealth::Running);
        let (events_tx, events) = broadcast::channel(8);
        let (runner, handle) = TileRunner::build(
            opener,
            Arc::new(InMemorySecretStore::new()),
            health,
            None,
            DecodeMode::Cpu,
            true,
            events,
            None,
            Arc::new(FrameSlot::default()),
            Arc::new(|| {}),
            SessionTuning::default(),
        );
        (runner, handle, (health_tx, events_tx))
    }

    #[test]
    fn target_and_visible_updates_do_not_queue_while_the_runner_is_blocked() {
        let (mut runner, handle, _rig) = build_with(FakeOpener::hanging());
        // The runner is not polled at all: it stands in for one stuck in a slow open.
        for i in 0..10_000u32 {
            handle.set_target(TileSize {
                w: 100 + i,
                h: 50 + i,
            });
            handle.set_visible(i % 2 == 0);
        }
        handle.set_target(TileSize { w: 1280, h: 720 });
        handle.set_visible(false);

        assert_eq!(runner.ctrl.len(), 0, "no per-frame message in the queue");
        assert!(runner.queue.is_empty());

        runner.apply_ui();
        assert_eq!(runner.target, TileSize { w: 1280, h: 720 });
        assert!(!runner.visible);
        // The flapping visibility collapsed into the one change that matters.
        assert_eq!(runner.queue, VecDeque::from([Event::Hidden]));

        runner.apply_ui();
        assert_eq!(runner.queue.len(), 1, "nothing new to apply");
    }

    #[test]
    fn the_latest_crop_reaches_the_runner() {
        let (mut runner, handle, _rig) = build_with(FakeOpener::hanging());
        let crop = CropRect::from_edges(0.25, 0.25, 0.75, 0.75);
        handle.set_crop(CropRect::from_edges(0.1, 0.1, 0.9, 0.9), false);
        handle.set_crop(crop, true);
        assert_eq!(runner.ctrl.len(), 0, "no per-frame message in the queue");
        runner.apply_ui();
        assert_eq!(runner.crop, (crop, true));
        handle.set_crop(CropRect::FULL, false);
        runner.apply_ui();
        assert_eq!(runner.crop, (CropRect::FULL, false));
    }

    #[tokio::test(start_paused = true)]
    async fn ui_spam_during_a_hanging_open_does_not_block_close() {
        let opener = FakeOpener::hanging();
        let rig = spawn_with(opener.clone());
        let mut view = rig.handle.state();
        tokio::time::sleep(Duration::from_millis(10)).await;

        for i in 0..10_000u32 {
            rig.handle.set_target(TileSize { w: i, h: i });
            rig.handle.set_visible(i % 2 == 0);
        }
        rig.handle.close();
        wait_closed(&mut view, Duration::from_secs(1)).await;
        assert_eq!(opener.cancelled.load(Ordering::SeqCst), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn a_switch_during_a_pending_open_is_deferred_and_close_still_cancels() {
        let hanging = FakeOpener::hanging();
        let (mut runner, handle, _rig) = build_with(hanging.clone());
        let other = FakeOpener::hanging();
        handle.switch_stream_to(other, StreamId::Sub);
        handle.close();

        let opener: Arc<dyn SourceOpener> = hanging.clone();
        let r = runner.open_session(&opener, true).await;

        assert!(matches!(r, Err(None)), "the open was cancelled");
        assert_eq!(runner.deferred.len(), 1, "the switch is kept, not lost");
        assert_eq!(runner.queue.front(), Some(&Event::Close));
        assert_eq!(hanging.cancelled.load(Ordering::SeqCst), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn stream_auth_failed_event_enters_auth_failed_with_encryption_key_hint() {
        let gate = Arc::new(tokio::sync::Notify::new());
        let opener = FakeOpener::gated(gate.clone());
        let (mut runner, _handle, _rig) = build_with(opener.clone());
        gate.notify_one();
        let opener_dyn: Arc<dyn SourceOpener> = opener;
        let session = runner.open_session(&opener_dyn, false).await.unwrap();
        let id = session.id.clone();
        runner.cur = Some(session);

        // An unrelated session id is ignored.
        runner
            .on_wake(Wake::Provider(Ok(ProviderEvent::StreamAuthFailed(
                SessionId::new("other-session"),
            ))))
            .await;
        assert!(runner.queue.is_empty());

        // Matching session id queues EncryptionKey and settles to AuthFailed with hint.
        runner
            .on_wake(Wake::Provider(Ok(ProviderEvent::StreamAuthFailed(id))))
            .await;
        assert_eq!(
            runner.queue.front(),
            Some(&Event::MediaError(MediaError::EncryptionKey))
        );
        runner.settle().await;
        assert_eq!(runner.state, State::AuthFailed);
        assert_eq!(runner.hint, Some(Hint::EncryptionKey));
    }

    #[tokio::test]
    async fn stream_ended_reason_reaches_the_tile_hint() {
        let (mut runner, _handle, _rig, id) = live_runner().await;
        runner
            .on_wake(Wake::Provider(Ok(ProviderEvent::StreamEnded(
                id,
                StreamEndReason::Offline,
            ))))
            .await;
        assert_eq!(
            runner.queue.front(),
            Some(&Event::StreamEnded(Some(Reason::Offline)))
        );
        runner.settle().await;
        assert_eq!(runner.hint, Some(Hint::Retrying(Reason::Offline)));
    }

    #[tokio::test]
    async fn an_offline_end_before_any_frame_shows_waking_not_a_failure() {
        let (mut runner, _handle, _rig, id) = live_runner().await;
        // Opened, but no frame yet.
        runner.state = State::Opening {
            since: std::time::Instant::now(),
        };
        runner
            .on_wake(Wake::Provider(Ok(ProviderEvent::StreamEnded(
                id,
                StreamEndReason::Offline,
            ))))
            .await;
        runner.settle().await;
        assert_eq!(runner.hint, Some(Hint::Waking));
        assert_eq!(runner.state.kind(), StateKind::Reconnecting);
    }

    /// A runner with an open fake session in `Live`, built but not spawned.
    async fn live_runner() -> (
        Runner,
        TileHandle,
        (
            watch::Sender<ProviderHealth>,
            broadcast::Sender<ProviderEvent>,
        ),
        SessionId,
    ) {
        let gate = Arc::new(tokio::sync::Notify::new());
        let opener = FakeOpener::gated(gate.clone());
        let (mut runner, handle, rig) = build_with(opener.clone());
        gate.notify_one();
        let opener_dyn: Arc<dyn SourceOpener> = opener;
        let session = runner.open_session(&opener_dyn, false).await.unwrap();
        let id = session.id.clone();
        runner.cur = Some(session);
        let now = std::time::Instant::now();
        runner.state = State::Live {
            since: now,
            healthy_since: now,
        };
        (runner, handle, rig, id)
    }

    /// Opens at once, or fails at once.
    struct QuickOpener {
        fail: bool,
        started: AtomicUsize,
    }

    impl QuickOpener {
        fn new(fail: bool) -> Arc<Self> {
            Arc::new(Self {
                fail,
                started: AtomicUsize::new(0),
            })
        }
    }

    impl SourceOpener for QuickOpener {
        fn open(&self) -> BoxFuture<'_, Result<StreamSession, Error>> {
            Box::pin(async move {
                self.started.fetch_add(1, Ordering::SeqCst);
                if self.fail {
                    return Err(Error::Offline { device: None });
                }
                Ok(StreamSession {
                    id: SessionId::new("quick-session"),
                    source: SourceDescriptor::Http {
                        kind: camdeck_core::caps::HttpKind::Mjpeg,
                        url: url::Url::parse("http://127.0.0.1/quick").unwrap(),
                        expires_at: None,
                    },
                })
            })
        }

        fn close<'a>(&'a self, _session: &'a SessionId) -> BoxFuture<'a, ()> {
            Box::pin(async {})
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_failing_sub_stream_is_tried_three_times_then_the_tile_stays_on_main() {
        let (mut runner, _handle, _rig, _id) = live_runner().await;
        let sub = QuickOpener::new(true);
        runner.switch(sub.clone(), Some(StreamId::Sub)).await;
        runner.settle().await;
        assert_eq!(sub.started.load(Ordering::SeqCst), 1);
        assert!(runner.upgrade_at().is_some(), "the next try waits");

        // The next try is not due before the pause ends.
        tokio::time::advance(UPGRADE_PAUSE / 2).await;
        runner.settle().await;
        assert_eq!(sub.started.load(Ordering::SeqCst), 1);

        for n in 2..=UPGRADE_TRIES {
            tokio::time::advance(UPGRADE_PAUSE).await;
            runner.settle().await;
            assert_eq!(sub.started.load(Ordering::SeqCst), n as usize);
        }
        tokio::time::advance(UPGRADE_PAUSE * 10).await;
        runner.settle().await;
        assert_eq!(
            sub.started.load(Ordering::SeqCst),
            UPGRADE_TRIES as usize,
            "no more tries in this live session"
        );
        assert_eq!(runner.upgrade_at(), None);
        assert_eq!(runner.stream, StreamId::Main);
        assert!(matches!(runner.state, State::Live { .. }));
        assert!(runner.cur.is_some(), "the main stream kept playing");
        assert_eq!(
            runner.want.as_ref().and_then(|w| w.last_error.as_deref()),
            Some("device offline"),
            "the reason the wanted stream failed is kept for the log"
        );
    }

    #[test]
    fn the_logged_reason_never_names_the_device() {
        let e = Error::Offline {
            device: Some(camdeck_core::ids::DeviceId::lan("SERIAL123")),
        };
        assert_eq!(log_reason(&e), "device offline");
        assert_eq!(log_reason(&Error::Timeout), "timed out");
    }

    #[tokio::test(start_paused = true)]
    async fn a_wanted_stream_that_fails_before_its_first_frame_keeps_the_reason() {
        let (mut runner, _handle, _rig, _id) = live_runner().await;
        let sub = QuickOpener::new(false);
        runner.switch(sub.clone(), Some(StreamId::Sub)).await;
        runner.settle().await;
        assert!(runner.pending.is_some());

        runner.on_pending_event(PipelineEvent::RtspStatus(404));
        assert!(runner.pending.is_none(), "the failed pipeline is closed");
        assert_eq!(runner.stream, StreamId::Main);
        assert_eq!(
            runner.want.as_ref().and_then(|w| w.last_error.as_deref()),
            Some("media error: RTSP status 404")
        );
        assert!(runner.upgrade_at().is_some(), "another try waits");
    }

    #[tokio::test(start_paused = true)]
    async fn a_sub_stream_that_opens_swaps_in_and_a_reopen_starts_on_main_again() {
        let (mut runner, _handle, _rig, _id) = live_runner().await;
        let sub = QuickOpener::new(false);
        runner.switch(sub.clone(), Some(StreamId::Sub)).await;
        runner.settle().await;
        assert_eq!(sub.started.load(Ordering::SeqCst), 1);
        assert!(matches!(
            runner.pending.as_ref().map(|p| &p.kind),
            Some(PendingKind::Switch(Some(StreamId::Sub)))
        ));
        assert_eq!(
            runner.stream,
            StreamId::Main,
            "main plays until the first frame"
        );

        runner.commit_pending();
        assert_eq!(runner.stream, StreamId::Sub);
        assert_eq!(runner.home_stream, StreamId::Main);
        runner.settle().await;
        assert_eq!(sub.started.load(Ordering::SeqCst), 1, "no try while on sub");

        // A reopen plays main and tries sub again with a fresh budget.
        let w = runner.want.as_mut().unwrap();
        w.tries = UPGRADE_TRIES;
        runner.state = State::Opening {
            since: std::time::Instant::now(),
        };
        runner.execute(Action::Open).await;
        assert_eq!(runner.stream, StreamId::Main);
        assert_eq!(runner.want.as_ref().unwrap().tries, 0);
    }

    #[tokio::test(start_paused = true)]
    async fn switching_back_to_main_drops_the_wanted_stream() {
        let (mut runner, _handle, _rig, _id) = live_runner().await;
        let sub = QuickOpener::new(true);
        runner.switch(sub.clone(), Some(StreamId::Sub)).await;
        runner.settle().await;
        assert!(runner.want.is_some());

        runner
            .switch(QuickOpener::new(false), Some(StreamId::Main))
            .await;
        assert!(runner.want.is_none());
        assert!(runner.pending.is_none(), "already on main: nothing to open");
        tokio::time::advance(UPGRADE_PAUSE * 2).await;
        runner.settle().await;
        assert_eq!(sub.started.load(Ordering::SeqCst), 1);
    }

    fn drain_ctrl(runner: &mut Runner) {
        while let Ok(c) = runner.ctrl.try_recv() {
            runner.apply_ctrl(c);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn recording_follows_the_live_pipeline_and_stops_on_stream_end() {
        let dir = tempfile::tempdir().unwrap();
        let (mut runner, handle, _rig, id) = live_runner().await;
        handle.start_recording("Cam", dir.path()).unwrap();
        drain_ctrl(&mut runner);
        assert!(runner.rec.as_ref().is_some_and(|r| r.is_active()));
        let (_, state) = handle.recording().expect("a recording is running");
        assert_eq!(state, RecordState::Recording);

        // The provider ends the session: the recording ends with it.
        runner
            .on_wake(Wake::Provider(Ok(ProviderEvent::StreamEnded(
                id,
                StreamEndReason::Other,
            ))))
            .await;
        runner.settle().await;
        assert_ne!(runner.state.kind(), StateKind::Live);
        assert!(runner.rec.is_none());
        assert!(handle.finish_recording(Duration::from_secs(5)));
        assert!(handle.recording().is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn stop_recording_detaches_and_close_all_stops() {
        let dir = tempfile::tempdir().unwrap();
        let (mut runner, handle, _rig, _id) = live_runner().await;
        handle.start_recording("Cam", dir.path()).unwrap();
        drain_ctrl(&mut runner);
        handle.stop_recording();
        drain_ctrl(&mut runner);
        assert!(runner.rec.is_none());
        assert!(handle.finish_recording(Duration::from_secs(5)));
        assert!(handle.recording().is_none());

        handle.start_recording("Cam", dir.path()).unwrap();
        drain_ctrl(&mut runner);
        let rec = Arc::clone(runner.rec.as_ref().unwrap());
        runner.close_all();
        assert!(!rec.is_active());
        assert!(rec.stop_and_wait(Duration::from_secs(5)));
        // No keyframe ever arrived, so no file was written.
        assert_eq!(rec.state(), RecordState::Done(None));
    }

    #[test]
    fn recording_does_not_start_on_a_tile_that_is_not_live() {
        let dir = tempfile::tempdir().unwrap();
        let (mut runner, handle, _rig) = build_with(FakeOpener::hanging());
        handle.start_recording("Cam", dir.path()).unwrap();
        drain_ctrl(&mut runner);
        assert!(
            runner.rec.is_none(),
            "an opening tile has nothing to record"
        );
    }

    async fn pause_recording_runner(runner: &mut Runner, handle: &TileHandle) {
        handle.set_visible(false);
        runner.apply_ui();
        runner.settle().await;
        assert_eq!(runner.state.kind(), StateKind::Live);
        tokio::time::advance(runner.tuning.hidden_pause).await;
        runner.on_wake(Wake::Timer).await;
        runner.settle().await;
        assert_eq!(runner.state, State::Paused);
    }

    #[tokio::test(start_paused = true)]
    async fn a_held_tile_stays_awake_while_the_ui_hides_it() {
        let (mut runner, handle, _rig, _id) = live_runner().await;
        let handle = Arc::new(handle);
        let hold = handle.hold_live();
        handle.set_visible(false);
        runner.apply_ui();
        assert!(runner.visible, "the hold keeps the tile visible");
        assert!(runner.queue.is_empty(), "no Hidden event is queued");
        tokio::time::advance(runner.tuning.hidden_pause).await;
        runner.on_wake(Wake::Timer).await;
        runner.settle().await;
        assert_eq!(runner.state.kind(), StateKind::Live);
        assert!(runner.cur.is_some(), "the session stays open");

        drop(hold);
        runner.apply_ui();
        assert!(
            !runner.visible,
            "the UI's hide applies once the hold is gone"
        );
        assert_eq!(runner.queue, VecDeque::from([Event::Hidden]));
    }

    #[tokio::test(start_paused = true)]
    async fn a_hold_wakes_a_tile_the_ui_already_paused() {
        let (mut runner, handle, _rig, _id) = live_runner().await;
        let handle = Arc::new(handle);
        handle.set_visible(false);
        runner.apply_ui();
        runner.settle().await;
        tokio::time::advance(runner.tuning.hidden_pause).await;
        runner.on_wake(Wake::Timer).await;
        runner.settle().await;
        assert_eq!(runner.state, State::Paused);

        let _hold = handle.hold_live();
        runner.apply_ui();
        runner.settle().await;
        assert_ne!(
            runner.state.kind(),
            StateKind::Paused,
            "the held tile is opening a session again"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn holds_counts_the_holds_alive() {
        let (_runner, handle, _rig, _id) = live_runner().await;
        let handle = Arc::new(handle);
        assert_eq!(handle.holds(), 0);
        let (a, b) = (handle.hold_live(), handle.hold_live());
        assert_eq!(handle.holds(), 2);
        drop(a);
        assert_eq!(handle.holds(), 1);
        drop(b);
        assert_eq!(handle.holds(), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn the_tile_hides_only_after_the_last_hold_goes() {
        let (mut runner, handle, _rig, _id) = live_runner().await;
        let handle = Arc::new(handle);
        handle.set_visible(false);
        let (a, b) = (handle.hold_live(), handle.hold_live());
        runner.apply_ui();
        assert!(runner.visible);
        drop(a);
        runner.apply_ui();
        assert!(runner.visible, "one hold is still left");
        drop(b);
        runner.apply_ui();
        assert!(!runner.visible);
    }

    #[tokio::test(start_paused = true)]
    async fn hidden_and_paused_tile_keeps_recording_and_resumes_on_visible() {
        let dir = tempfile::tempdir().unwrap();
        let (mut runner, handle, _rig, _id) = live_runner().await;
        handle.start_recording("Cam", dir.path()).unwrap();
        drain_ctrl(&mut runner);
        let rec = Arc::clone(runner.rec.as_ref().unwrap());
        let started = rec.since();

        pause_recording_runner(&mut runner, &handle).await;
        assert!(runner.cur.is_some(), "session stays open while recording");
        assert!(rec.is_active(), "recording keeps running while paused");
        assert_eq!(handle.recording(), Some((started, RecordState::Recording)));

        handle.set_visible(true);
        runner.apply_ui();
        runner.settle().await;
        assert_eq!(runner.state.kind(), StateKind::Live);
        assert!(runner.cur.is_some());
        assert!(rec.is_active());
        assert_eq!(handle.recording(), Some((started, RecordState::Recording)));

        runner.close_all();
        assert!(rec.stop_and_wait(Duration::from_secs(5)));
    }

    #[tokio::test(start_paused = true)]
    async fn stop_recording_while_paused_closes_kept_session() {
        let dir = tempfile::tempdir().unwrap();
        let (mut runner, handle, _rig, _id) = live_runner().await;
        handle.start_recording("Cam", dir.path()).unwrap();
        drain_ctrl(&mut runner);

        pause_recording_runner(&mut runner, &handle).await;
        assert!(runner.cur.is_some());

        handle.stop_recording();
        drain_ctrl(&mut runner);
        runner.publish();
        assert!(runner.rec.is_none());
        assert!(
            runner.cur.is_none(),
            "kept session closes when recording stops"
        );
        assert_eq!(runner.state, State::Paused);
        assert!(handle.finish_recording(Duration::from_secs(5)));
    }

    #[tokio::test(start_paused = true)]
    async fn stream_end_while_paused_stops_recording_and_closes_session() {
        let dir = tempfile::tempdir().unwrap();
        let (mut runner, handle, _rig, id) = live_runner().await;
        handle.start_recording("Cam", dir.path()).unwrap();
        drain_ctrl(&mut runner);
        let rec = Arc::clone(runner.rec.as_ref().unwrap());

        pause_recording_runner(&mut runner, &handle).await;

        runner
            .on_wake(Wake::Provider(Ok(ProviderEvent::StreamEnded(
                id,
                StreamEndReason::Other,
            ))))
            .await;
        runner.settle().await;
        assert_eq!(runner.state, State::Paused);
        assert!(runner.cur.is_none());
        assert!(runner.rec.is_none());
        assert!(!rec.is_active());
        assert!(rec.stop_and_wait(Duration::from_secs(5)));
    }

    #[tokio::test(start_paused = true)]
    async fn stopped_recorder_while_paused_closes_kept_session() {
        let dir = tempfile::tempdir().unwrap();
        let (mut runner, handle, _rig, _id) = live_runner().await;
        handle.start_recording("Cam", dir.path()).unwrap();
        drain_ctrl(&mut runner);
        let rec = Arc::clone(runner.rec.as_ref().unwrap());

        pause_recording_runner(&mut runner, &handle).await;

        // Simulate the recorder stopping on its own (e.g. DiskFull) without Ctrl::Record(None).
        rec.stop();
        assert!(rec.stop_and_wait(Duration::from_secs(5)));
        runner.on_wake(Wake::Poll).await;
        runner.settle().await;
        assert!(runner.rec.is_none());
        assert!(
            runner.cur.is_none(),
            "paused stream released once recorder ends"
        );
        assert_eq!(runner.state, State::Paused);
    }

    /// A camera that answers every open with "offline" after a few seconds, like an EZVIZ
    /// camera asleep behind the cloud (5404).
    struct OfflineOpener {
        delay: Duration,
        started: AtomicUsize,
    }

    impl SourceOpener for OfflineOpener {
        fn open(&self) -> BoxFuture<'_, Result<StreamSession, Error>> {
            Box::pin(async move {
                self.started.fetch_add(1, Ordering::SeqCst);
                tokio::time::sleep(self.delay).await;
                Err(Error::Offline { device: None })
            })
        }

        fn close<'a>(&'a self, _session: &'a SessionId) -> BoxFuture<'a, ()> {
            Box::pin(async {})
        }
    }

    /// Regression: leaving playback (every live tile hidden for minutes) must reopen a tile
    /// that was failing before it, not leave it on "can't connect" forever.
    #[tokio::test(start_paused = true)]
    async fn a_failing_tile_hidden_for_playback_reopens_when_shown_again() {
        let opener = Arc::new(OfflineOpener {
            delay: Duration::from_secs(7),
            started: AtomicUsize::new(0),
        });
        let rig = spawn_with(opener.clone());
        // Several failures: the tile is on its slow retry.
        tokio::time::sleep(Duration::from_secs(300)).await;
        let before = opener.started.load(Ordering::SeqCst);
        assert!(before >= 4, "kept retrying while visible: {before}");

        rig.handle.set_visible(false);
        tokio::time::sleep(Duration::from_secs(30 * 60)).await;
        let hidden = opener.started.load(Ordering::SeqCst);
        assert!(hidden <= before + 1, "no retries while hidden");

        rig.handle.set_visible(true);
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(
            opener.started.load(Ordering::SeqCst),
            hidden + 1,
            "reopens as soon as it is shown again"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_failing_tile_publishes_its_next_retry() {
        let opener = Arc::new(OfflineOpener {
            delay: Duration::ZERO,
            started: AtomicUsize::new(0),
        });
        let rig = spawn_with(opener.clone());
        let view = rig.handle.state();
        tokio::time::sleep(Duration::from_millis(100)).await;
        let now = Instant::now().into_std();
        let retry = view.borrow().retry.expect("a retry is pending");
        assert_eq!(view.borrow().state, StateKind::Reconnecting);
        assert_eq!(retry.attempt, 1);
        let left = retry.at - now;
        assert!(
            left >= Duration::from_millis(1_400) && left <= Duration::from_millis(2_400),
            "first retry after about 2 s: {left:?}"
        );
        // Ten minutes on, the retries run every minute and the count keeps going.
        tokio::time::sleep(Duration::from_secs(600)).await;
        let retry = view.borrow().retry.expect("still retrying");
        assert!(retry.attempt >= 10, "attempt {}", retry.attempt);
        assert!(retry.at - Instant::now().into_std() <= Duration::from_secs(72));
    }

    /// Regression: a short playback hides the tiles for less than the pause delay. The
    /// failed tile must retry as soon as it is shown again, not when its slow retry is due.
    #[tokio::test(start_paused = true)]
    async fn a_failing_tile_hidden_briefly_retries_when_shown_again() {
        for hide in [1u64, 4, 9, 11, 25, 59, 61] {
            let opener = Arc::new(OfflineOpener {
                delay: Duration::ZERO,
                started: AtomicUsize::new(0),
            });
            let rig = spawn_with(opener.clone());
            tokio::time::sleep(Duration::from_secs(300)).await;
            rig.handle.set_visible(false);
            tokio::time::sleep(Duration::from_secs(hide)).await;
            let at_show = opener.started.load(Ordering::SeqCst);
            rig.handle.set_visible(true);
            tokio::time::sleep(Duration::from_secs(1)).await;
            assert!(
                opener.started.load(Ordering::SeqCst) > at_show,
                "hidden {hide} s: no retry right after showing again"
            );
        }
    }

    /// A camera whose open always fails while the provider lists it as `listed`.
    struct ListedOpener {
        listed: Mutex<Option<bool>>,
        started: AtomicUsize,
    }

    impl ListedOpener {
        fn new(listed: Option<bool>) -> Arc<Self> {
            Arc::new(Self {
                listed: Mutex::new(listed),
                started: AtomicUsize::new(0),
            })
        }

        fn list_as(&self, listed: Option<bool>) {
            *self.listed.lock().unwrap() = listed;
        }

        fn opens(&self) -> usize {
            self.started.load(Ordering::SeqCst)
        }
    }

    impl SourceOpener for ListedOpener {
        fn open(&self) -> BoxFuture<'_, Result<StreamSession, Error>> {
            Box::pin(async move {
                self.started.fetch_add(1, Ordering::SeqCst);
                Err(Error::Offline { device: None })
            })
        }

        fn close<'a>(&'a self, _session: &'a SessionId) -> BoxFuture<'a, ()> {
            Box::pin(async {})
        }

        fn device_online(&self) -> BoxFuture<'_, Option<bool>> {
            Box::pin(async move { *self.listed.lock().unwrap() })
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_camera_listed_offline_is_not_retried_and_shows_offline() {
        let opener = ListedOpener::new(Some(false));
        let rig = spawn_with(opener.clone());
        let view = rig.handle.state();
        tokio::time::sleep(Duration::from_secs(600)).await;
        assert_eq!(opener.opens(), 1, "one try, then it waits");
        let v = view.borrow().clone();
        assert_eq!(v.state, StateKind::DeviceOffline);
        assert_eq!(v.hint, Some(Hint::DeviceOffline));
        assert!(v.retry.is_none(), "no retry is scheduled");
    }

    #[tokio::test(start_paused = true)]
    async fn an_online_or_unlisted_camera_keeps_the_backoff() {
        for listed in [Some(true), None] {
            let opener = ListedOpener::new(listed);
            let rig = spawn_with(opener.clone());
            let view = rig.handle.state();
            tokio::time::sleep(Duration::from_secs(300)).await;
            assert!(opener.opens() >= 4, "{listed:?}: {}", opener.opens());
            assert_ne!(view.borrow().state, StateKind::DeviceOffline);
            drop(rig);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_device_list_that_says_online_again_reopens_the_tile() {
        let opener = ListedOpener::new(Some(false));
        let rig = spawn_with(opener.clone());
        let view = rig.handle.state();
        tokio::time::sleep(Duration::from_secs(120)).await;
        assert_eq!(view.borrow().state, StateKind::DeviceOffline);

        // A list change that still says offline changes nothing.
        rig._events.send(ProviderEvent::DevicesChanged).unwrap();
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(opener.opens(), 1);
        assert_eq!(view.borrow().state, StateKind::DeviceOffline);

        opener.list_as(Some(true));
        rig._events.send(ProviderEvent::DevicesChanged).unwrap();
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(
            opener.opens(),
            2,
            "reopened as soon as the list says online"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn retry_reopens_a_camera_listed_offline() {
        let opener = ListedOpener::new(Some(false));
        let rig = spawn_with(opener.clone());
        let view = rig.handle.state();
        tokio::time::sleep(Duration::from_secs(120)).await;
        assert_eq!(view.borrow().state, StateKind::DeviceOffline);
        rig.handle.retry();
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(opener.opens(), 2);
        // The camera is still listed offline, so it settles again.
        assert_eq!(view.borrow().state, StateKind::DeviceOffline);
    }

    /// Waits for a tile to settle as offline: the camera is listed offline at first.
    async fn offline_rig(opener: &Arc<ListedOpener>) -> (Rig, watch::Receiver<TileView>) {
        let rig = spawn_with(opener.clone());
        let view = rig.handle.state();
        tokio::time::sleep(Duration::from_secs(10)).await;
        assert_eq!(view.borrow().state, StateKind::DeviceOffline);
        (rig, view)
    }

    #[tokio::test(start_paused = true)]
    async fn an_unanswered_list_check_is_asked_again_until_the_camera_is_online() {
        let opener = ListedOpener::new(Some(false));
        let (rig, view) = offline_rig(&opener).await;

        // The list changes, but the provider cannot say where the camera is.
        opener.list_as(None);
        rig._events.send(ProviderEvent::DevicesChanged).unwrap();
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(view.borrow().state, StateKind::DeviceOffline);
        assert_eq!(opener.opens(), 1);

        // Still no answer a minute later: still waiting, and still asking.
        tokio::time::sleep(Duration::from_secs(80)).await;
        assert_eq!(view.borrow().state, StateKind::DeviceOffline);
        assert_eq!(opener.opens(), 1);

        // The camera is listed online; the next slow check reopens the tile with no event.
        opener.list_as(Some(true));
        tokio::time::sleep(Duration::from_secs(80)).await;
        assert!(opener.opens() >= 2, "reopened by the slow check");
        drop(rig);
    }

    #[tokio::test(start_paused = true)]
    async fn a_list_that_says_offline_arms_no_slow_check() {
        let opener = ListedOpener::new(Some(false));
        let (rig, _view) = offline_rig(&opener).await;
        rig._events.send(ProviderEvent::DevicesChanged).unwrap();
        tokio::time::sleep(Duration::from_secs(1)).await;
        // The list only changes its answer silently: nothing asks, so nothing reopens.
        opener.list_as(Some(true));
        tokio::time::sleep(Duration::from_secs(600)).await;
        assert_eq!(opener.opens(), 1);
        drop(rig);
    }

    #[tokio::test(start_paused = true)]
    async fn a_provider_that_comes_back_reopens_an_offline_tile_listed_online() {
        let opener = ListedOpener::new(Some(false));
        let (rig, view) = offline_rig(&opener).await;

        // The bridge restarts; the camera is listed online afterwards.
        rig._health
            .send(ProviderHealth::Unavailable {
                reason: "restart".into(),
            })
            .unwrap();
        tokio::time::sleep(Duration::from_secs(1)).await;
        opener.list_as(Some(true));
        rig._health.send(ProviderHealth::Running).unwrap();
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(opener.opens(), 2, "ProviderUp asked the list and reopened");
        assert_ne!(view.borrow().state, StateKind::ProviderUnavailable);
        drop(rig);
    }

    #[tokio::test(start_paused = true)]
    async fn a_provider_that_comes_back_without_an_answer_keeps_asking() {
        let opener = ListedOpener::new(Some(false));
        let (rig, _view) = offline_rig(&opener).await;
        rig._health
            .send(ProviderHealth::Unavailable {
                reason: "restart".into(),
            })
            .unwrap();
        tokio::time::sleep(Duration::from_secs(1)).await;
        opener.list_as(None);
        rig._health.send(ProviderHealth::Running).unwrap();
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(opener.opens(), 1, "no answer yet");
        opener.list_as(Some(true));
        tokio::time::sleep(Duration::from_secs(80)).await;
        assert!(opener.opens() >= 2, "the slow check found it online");
        drop(rig);
    }

    #[tokio::test(start_paused = true)]
    async fn a_list_that_turns_offline_stops_a_tile_in_backoff() {
        let opener = ListedOpener::new(Some(true));
        let rig = spawn_with(opener.clone());
        let view = rig.handle.state();
        tokio::time::sleep(Duration::from_secs(60)).await;
        assert_ne!(view.borrow().state, StateKind::DeviceOffline);

        opener.list_as(Some(false));
        rig._events.send(ProviderEvent::DevicesChanged).unwrap();
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(view.borrow().state, StateKind::DeviceOffline);
        let opens = opener.opens();
        tokio::time::sleep(Duration::from_secs(600)).await;
        assert_eq!(opener.opens(), opens, "no retry once it is offline");
    }
}
