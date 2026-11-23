//! Owner: T17. Per-tile session runner.
//!
//! One tokio task per tile owns the session [`Machine`], the live [`PipelineHandle`] and an
//! optional second pipeline (an `expires_at` refresh or a main/sub switch). It turns
//! pipeline events, the provider's `StreamEnded` for its own session, provider health, GPU
//! status and its own stall timer into machine [`Event`]s and executes the [`Action`]s.
//! Make-before-break: the second pipeline decodes without a slot; on its first frame it
//! takes the tile's slot and the old one lets go, so the UI's slot never changes.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use camdeck_core::caps::{DecodeMode, StreamId};
use camdeck_core::error::{Error, MediaError};
use camdeck_core::frame::{FrameSlot, RepaintFn, TileSize};
use camdeck_core::ids::SessionId;
use camdeck_core::secret::SecretStore;
use camdeck_core::source::SourceDescriptor;
use camdeck_core::traits::{ProviderEvent, ProviderHealth, Snapshot, SourceOpener};
use tokio::sync::{broadcast, mpsc, oneshot, watch};
use tokio::time::{Instant, MissedTickBehavior};

use crate::device_manager::{DeviceManager, GpuStatus, HOUSEKEEPING_INTERVAL};
use crate::path::{DecodePath, TileView};
use crate::pipeline::{Pipeline, PipelineEvent, PipelineHandle};
use crate::session::{
    Action, Event, Hint, Machine, REFRESH_LEAD, STALL, State, StateKind, default_backoff,
};
use crate::snapshot;

/// Longest wait for `SourceOpener::open` before it counts as a timeout.
pub const OPEN_TIMEOUT: Duration = Duration::from_secs(10);
/// Longest wait for the decoded-frame JPEG of a snapshot.
pub const SNAPSHOT_TIMEOUT: Duration = Duration::from_secs(10);
/// How often the runner checks for stalls (and GPU housekeeping, every
/// [`HOUSEKEEPING_INTERVAL`]).
const POLL: Duration = Duration::from_secs(1);
/// Default tile size until the UI sets one.
const DEFAULT_TARGET: TileSize = TileSize { w: 640, h: 360 };

type JpegRx = oneshot::Receiver<Result<Vec<u8>, Error>>;

enum Ctrl {
    Visible(bool),
    Target(TileSize),
    Switch(Arc<dyn SourceOpener>, Option<StreamId>),
    Retry,
    Resume,
    Close,
    Snapshot(oneshot::Sender<Result<JpegRx, Error>>),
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
        let now = Instant::now();
        let initial = TileView {
            state: StateKind::Opening,
            path: None,
            hint: None,
            stream: StreamId::Main,
        };
        let (view_tx, view) = watch::channel(initial);
        let (ctrl_tx, ctrl_rx) = mpsc::unbounded_channel();
        let gpu_rx = gpu.as_ref().map(|g| g.subscribe());
        let gpu_gen = gpu.as_ref().and_then(|g| g.device()).map_or(0, |(_, g)| g);
        let health_up = is_up(&health.borrow());
        let runner = Runner {
            machine: Machine::new(default_backoff()),
            state: State::Opening {
                since: now.into_std(),
            },
            opener,
            store,
            health,
            health_open: true,
            health_up,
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
            visible: true,
            cur: None,
            pending: None,
            ticks: Vec::new(),
            expires_tick: None,
            hint: None,
            stream: StreamId::Main,
            view_tx,
            ctrl: ctrl_rx,
            queue: VecDeque::new(),
            polls: 0,
        };
        tokio::spawn(runner.run());
        TileHandle {
            ctrl: ctrl_tx,
            view,
            device_snapshot,
        }
    }
}

/// The UI's side of a tile runner. Dropping it closes the tile.
pub struct TileHandle {
    ctrl: mpsc::UnboundedSender<Ctrl>,
    view: watch::Receiver<TileView>,
    device_snapshot: Option<Arc<dyn Snapshot>>,
}

impl TileHandle {
    /// The tile's state, decode path, hint and stream; updated on every change.
    pub fn state(&self) -> watch::Receiver<TileView> {
        self.view.clone()
    }

    pub fn set_visible(&self, visible: bool) {
        let _ = self.ctrl.send(Ctrl::Visible(visible));
    }

    pub fn set_target(&self, target: TileSize) {
        let _ = self.ctrl.send(Ctrl::Target(target));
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

    async fn frame_jpeg(&self) -> Result<Vec<u8>, Error> {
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

/// One open session and its pipeline.
struct Session {
    pipe: PipelineHandle,
    id: SessionId,
    opener: Arc<dyn SourceOpener>,
    events: mpsc::Receiver<PipelineEvent>,
    events_open: bool,
    path: Option<DecodePath>,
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

enum Wake {
    Ctrl(Option<Ctrl>),
    Pipe(Role, Option<PipelineEvent>),
    Health(bool),
    Provider(Result<ProviderEvent, broadcast::error::RecvError>),
    Gpu(Option<GpuStatus>),
    Timer,
    Poll,
}

struct Runner {
    machine: Machine,
    state: State,
    opener: Arc<dyn SourceOpener>,
    store: Arc<dyn SecretStore>,
    health: watch::Receiver<ProviderHealth>,
    health_open: bool,
    health_up: bool,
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
    visible: bool,
    cur: Option<Session>,
    pending: Option<Pending>,
    ticks: Vec<Instant>,
    expires_tick: Option<Instant>,
    hint: Option<Hint>,
    stream: StreamId,
    view_tx: watch::Sender<TileView>,
    ctrl: mpsc::UnboundedReceiver<Ctrl>,
    queue: VecDeque<Event>,
    polls: u64,
}

fn is_up(h: &ProviderHealth) -> bool {
    matches!(h, ProviderHealth::Running)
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
        self.drain().await;
        self.publish();
        let mut poll = tokio::time::interval(POLL);
        poll.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            let next = self.ticks.iter().copied().chain(self.expires_tick).min();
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
                e = recv_opt(cur_rx) => Wake::Pipe(Role::Live, e),
                e = recv_opt(pend_rx) => Wake::Pipe(Role::Pending, e),
                r = self.health.changed(), if self.health_open => {
                    if r.is_err() {
                        self.health_open = false;
                    }
                    Wake::Health(is_up(&self.health.borrow_and_update()))
                }
                e = self.events.recv(), if self.events_open => Wake::Provider(e),
                g = gpu_changed(self.gpu_rx.as_mut()) => Wake::Gpu(g),
                () = sleep_opt(next) => Wake::Timer,
                _ = poll.tick() => Wake::Poll,
            };
            if !self.on_wake(wake).await {
                break;
            }
            self.drain().await;
            self.publish();
            if self.state == State::Closed {
                break;
            }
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
            Wake::Pipe(role, e) => self.on_pipe(role, e).await,
            Wake::Health(up) => {
                if up != self.health_up {
                    self.health_up = up;
                    let ev = if up {
                        Event::ProviderUp
                    } else {
                        Event::ProviderDown
                    };
                    self.queue.push_back(ev);
                }
            }
            Wake::Provider(Ok(ProviderEvent::StreamEnded(id))) => {
                if self.cur.as_ref().is_some_and(|s| s.id == id) {
                    tracing::debug!("provider ended the tile's session");
                    self.queue.push_back(Event::StreamEnded);
                } else if self.pending.as_ref().is_some_and(|p| p.s.id == id) {
                    self.pending_failed(Error::Offline { device: None });
                }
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
            }
            Wake::Poll => self.on_poll(now),
        }
        true
    }

    async fn on_ctrl(&mut self, c: Ctrl) {
        match c {
            Ctrl::Visible(v) => {
                self.visible = v;
                if let Some(s) = &self.cur {
                    s.pipe.set_visible(v);
                }
                self.queue
                    .push_back(if v { Event::Visible } else { Event::Hidden });
            }
            Ctrl::Target(t) => {
                self.target = t;
                if let Some(s) = &self.cur {
                    s.pipe.set_target(t);
                }
                if let Some(p) = &self.pending {
                    p.s.pipe.set_target(t);
                }
            }
            Ctrl::Switch(opener, stream) => self.switch(opener, stream).await,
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
        }
    }

    async fn switch(&mut self, opener: Arc<dyn SourceOpener>, stream: Option<StreamId>) {
        let live = matches!(self.state, State::Live { .. }) && self.cur.is_some();
        if live {
            if let Some(p) = self.pending.take() {
                close_session(p.s);
            }
            match self.open_session(&opener, true).await {
                Ok(s) => {
                    self.pending = Some(Pending {
                        s,
                        kind: PendingKind::Switch(stream),
                    });
                }
                Err(_) => tracing::debug!("stream switch failed to open; keeping the old stream"),
            }
            return;
        }
        // Not live: the next open uses the new stream; an opening session restarts on it.
        self.opener = opener;
        if let Some(s) = stream {
            self.stream = s;
        }
        if matches!(self.state, State::Opening { .. }) {
            self.execute(Action::Open).await;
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
                    self.queue.push_back(Event::StreamEnded);
                }
                Role::Pending => self.pending_failed(Error::Offline { device: None }),
            }
            return;
        };
        if role == Role::Pending {
            return self.on_pending_event(e);
        }
        match e {
            PipelineEvent::FirstFrame { path, .. } => {
                if let Some(s) = &mut self.cur {
                    s.path = Some(path);
                }
                // Only an opening session goes live on its first frame; during a refresh the
                // first frame that counts is the new session's.
                if matches!(self.state, State::Opening { .. }) {
                    self.queue.push_back(Event::FirstFrame);
                }
            }
            PipelineEvent::HwFallback => {
                if let Some(s) = &mut self.cur {
                    s.path = Some(DecodePath::Cpu);
                }
            }
            PipelineEvent::Error(m) => self.queue.push_back(Event::MediaError(m)),
            PipelineEvent::RtspStatus(code) => self
                .queue
                .push_back(Event::MediaError(MediaError::RtspStatus(code))),
            PipelineEvent::Ended => self.queue.push_back(Event::StreamEnded),
        }
    }

    fn on_pending_event(&mut self, e: PipelineEvent) {
        match e {
            PipelineEvent::FirstFrame { path, .. } => {
                if let Some(p) = &mut self.pending {
                    p.s.path = Some(path);
                }
                match self.pending.as_ref().map(|p| &p.kind) {
                    Some(PendingKind::Refresh) => self.queue.push_back(Event::FirstFrame),
                    Some(PendingKind::Switch(_)) => self.commit_pending(),
                    None => {}
                }
            }
            PipelineEvent::HwFallback => {
                if let Some(p) = &mut self.pending {
                    p.s.path = Some(DecodePath::Cpu);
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
        if let PendingKind::Switch(stream) = p.kind {
            self.opener = p.s.opener.clone();
            if let Some(stream) = stream {
                self.stream = stream;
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
            } else if watching && now.duration_since(s.last_progress) >= STALL {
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

    /// Runs queued events through the machine until it settles, publishing every state.
    async fn drain(&mut self) {
        while let Some(ev) = self.queue.pop_front() {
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
                self.expires_tick = None;
                let opener = self.opener.clone();
                match self.open_session(&opener, false).await {
                    Ok(s) => {
                        self.arm_expiry(s.expires_at);
                        self.cur = Some(s);
                        self.queue.push_back(Event::OpenOk);
                    }
                    Err(ev) => self.queue.push_back(ev),
                }
            }
            Action::CloseSession => self.close_all(),
            Action::StartRefresh => {
                if let Some(p) = self.pending.take() {
                    close_session(p.s);
                }
                let opener = self.opener.clone();
                match self.open_session(&opener, true).await {
                    Ok(s) => {
                        self.pending = Some(Pending {
                            s,
                            kind: PendingKind::Refresh,
                        });
                    }
                    Err(ev) => self.queue.push_back(ev),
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
    /// without a slot. Errors come back as the machine event to feed.
    async fn open_session(
        &mut self,
        opener: &Arc<dyn SourceOpener>,
        pending: bool,
    ) -> Result<Session, Event> {
        let opened = match tokio::time::timeout(OPEN_TIMEOUT, opener.open()).await {
            Ok(r) => r,
            Err(_) => Err(Error::Timeout),
        };
        let session = match opened {
            Ok(s) => s,
            Err(e) => {
                // T10: while the provider is down an open error is a provider outage.
                return Err(if is_up(&self.health.borrow()) {
                    Event::OpenErr(e)
                } else {
                    Event::ProviderDown
                });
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
                    return Err(Event::OpenErr(e));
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
        if pending {
            pipe.set_slot(None);
        } else {
            pipe.set_visible(self.visible);
        }
        Ok(Session {
            pipe,
            id: session.id,
            opener: opener.clone(),
            events: rx,
            events_open: true,
            path: None,
            expires_at,
            frames_seen: 0,
            last_progress: Instant::now(),
        })
    }

    /// ExpiresSoon fires [`REFRESH_LEAD`] before `expires_at`.
    fn arm_expiry(&mut self, expires_at: Option<SystemTime>) {
        self.expires_tick = expires_at.map(|at| {
            let left = at
                .duration_since(SystemTime::now())
                .unwrap_or(Duration::ZERO);
            Instant::now() + left.saturating_sub(REFRESH_LEAD)
        });
    }

    fn close_all(&mut self) {
        if let Some(p) = self.pending.take() {
            close_session(p.s);
        }
        if let Some(s) = self.cur.take() {
            close_session(s);
        }
        self.expires_tick = None;
    }

    fn publish(&mut self) {
        let state = self.state.kind();
        if state == StateKind::Live {
            self.hint = None;
        }
        let view = TileView {
            state,
            path: self.cur.as_ref().and_then(|s| s.path),
            hint: self.hint,
            stream: self.stream.clone(),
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

/// Stops the pipeline now and tells the provider in the background (best effort).
fn close_session(mut s: Session) {
    s.pipe.set_slot(None);
    s.pipe.close();
    let opener = s.opener;
    let id = s.id;
    tokio::spawn(async move { opener.close(&id).await });
}
