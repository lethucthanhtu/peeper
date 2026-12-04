//! Peeper's side of the AI agent (MCP) link (ADR-0035).
//!
//! `peeper-mcp` (the stdio server an AI client launches) connects to a named pipe only this
//! Windows user can open ([`crate::mcp_pipe`]) and sends one tool call per line
//! ([`camdeck_mcp_proto`]). This module has two halves:
//!
//! - the **endpoint** runs on the async runtime: it accepts connections, answers `hello`, refuses
//!   calls the two Settings switches do not allow, logs the tool name of every call (never an
//!   argument or a result) and hands the rest to the UI thread over a channel;
//! - the **handler** runs on the UI thread, between frames, because it reads and changes
//!   [`AppState`]. It re-checks the switches, so a switch turned off a moment ago wins.
//!
//! Agents never see a serial number, an address or a picture URL: cameras are named by display
//! name and an opaque id ([`camdeck_mcp_proto::camera_id`]).

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use camdeck_config::model::{DetectMode, Grid};
use camdeck_core::frame::RepaintFn;
use camdeck_core::ids::{AlarmId, DeviceId};
use camdeck_core::sync::lock;
use camdeck_mcp_proto::{
    AlarmInfo, AlarmPicture, AppStatus, Call, CameraInfo, ErrorCode, Failure, MAX_PTZ_MS, PROTOCOL,
    Reply, Request, Response, UpdateInfo, camera_id, read_frame, write_frame,
};
use camdeck_media::session::StateKind;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use tokio::io::{AsyncRead, AsyncWrite, BufReader};
use tokio::sync::oneshot;

use crate::app::CamDeckApp;
use crate::state::{AppState, Msg, PtzCmd, UpdateStatus};
use crate::ui::TileSource;

/// Longest a tool call may take before the agent gets a timeout.
const CALL_TIMEOUT: Duration = Duration::from_secs(20);
/// Most agents connected at once; one more is turned away.
const MAX_AGENTS: usize = 8;
/// Alarm pictures attached to one answer, and the largest one attached.
const MAX_PICTURES: usize = 6;
const MAX_PICTURE_BYTES: usize = 2 * 1024 * 1024;

/// One tool call on its way to the UI thread, and where its answer goes.
pub struct Job {
    pub call: Call,
    pub reply: oneshot::Sender<Result<Reply, Failure>>,
}

/// What the endpoint and the UI thread share: the two switches and the agent count.
#[derive(Default)]
pub struct Shared {
    allow: AtomicBool,
    control: AtomicBool,
    agents: AtomicUsize,
}

impl Shared {
    /// Mirrors Settings > Advanced; the app calls this after every message it handles.
    pub fn set_gates(&self, allow: bool, control: bool) {
        self.allow.store(allow, Ordering::Relaxed);
        // Control without access would be meaningless; the reducer keeps them consistent too.
        self.control.store(allow && control, Ordering::Relaxed);
    }

    pub fn gates(&self) -> (bool, bool) {
        (
            self.allow.load(Ordering::Relaxed),
            self.control.load(Ordering::Relaxed),
        )
    }

    pub fn agents(&self) -> usize {
        self.agents.load(Ordering::Relaxed)
    }
}

/// Counts one connection while it lives.
struct AgentGuard(Arc<Shared>);

impl AgentGuard {
    fn enter(shared: &Arc<Shared>) -> Option<AgentGuard> {
        // The accept loop is the only place that adds, so a plain check then add is enough.
        if shared.agents.load(Ordering::Relaxed) >= MAX_AGENTS {
            return None;
        }
        shared.agents.fetch_add(1, Ordering::Relaxed);
        Some(AgentGuard(shared.clone()))
    }
}

impl Drop for AgentGuard {
    fn drop(&mut self) {
        self.0.agents.fetch_sub(1, Ordering::Relaxed);
    }
}

/// What a connection needs to do its work.
pub struct Ctx {
    pub shared: Arc<Shared>,
    pub jobs: Sender<Job>,
    pub repaint: RepaintFn,
}

/// The app's end of the link: the shared switches, and the calls waiting for the UI thread.
pub struct Mcp {
    pub shared: Arc<Shared>,
    tx: Sender<Job>,
    rx: Mutex<Receiver<Job>>,
}

impl Default for Mcp {
    fn default() -> Self {
        let (tx, rx) = std::sync::mpsc::channel();
        Mcp {
            shared: Arc::default(),
            tx,
            rx: Mutex::new(rx),
        }
    }
}

impl Mcp {
    /// Starts the pipe server on `handle`.
    pub fn start(&self, handle: &tokio::runtime::Handle, pipe: String, repaint: RepaintFn) {
        let ctx = Arc::new(Ctx {
            shared: self.shared.clone(),
            jobs: self.tx.clone(),
            repaint,
        });
        handle.spawn(serve(pipe, ctx));
    }

    /// The calls that arrived since the last frame.
    pub fn take_jobs(&self) -> Vec<Job> {
        lock(&self.rx).try_iter().collect()
    }
}

// ---------------------------------------------------------------------------------------------
// The endpoint

/// Accepts connections on `pipe` for as long as the runtime lives.
pub async fn serve(pipe: String, ctx: Arc<Ctx>) {
    let mut server = match crate::mcp_pipe::new_server(&pipe, true) {
        Ok(s) => s,
        Err(e) => {
            tracing::warn!(error = %e, "the AI agent pipe could not be created");
            return;
        }
    };
    loop {
        if server.connect().await.is_ok() {
            match AgentGuard::enter(&ctx.shared) {
                Some(guard) => {
                    let conn = ctx.clone();
                    tracing::info!("AI agent connected");
                    tokio::spawn(async move {
                        connection(server, &conn).await;
                        drop(guard);
                        tracing::info!("AI agent disconnected");
                        (conn.repaint)();
                    });
                    (ctx.repaint)();
                }
                None => tracing::warn!("too many AI agents; one was turned away"),
            }
        }
        server = loop {
            match crate::mcp_pipe::new_server(&pipe, false) {
                Ok(s) => break s,
                Err(e) => {
                    tracing::warn!(error = %e, "the AI agent pipe could not be renewed");
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
            }
        };
    }
}

/// Serves one connection until the agent hangs up.
pub async fn connection<S>(io: S, ctx: &Ctx)
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let (r, mut w) = tokio::io::split(io);
    let mut r = BufReader::new(r);
    loop {
        let req: Request = match read_frame(&mut r).await {
            Ok(Some(req)) => req,
            Ok(None) => return,
            Err(e) => {
                tracing::debug!(kind = ?e.kind(), "AI agent sent a bad frame");
                return;
            }
        };
        let out = match answer(ctx, req.call).await {
            Ok(reply) => Response::ok(req.id, reply),
            Err(failure) => Response::err(req.id, failure),
        };
        if write_frame(&mut w, &out).await.is_err() {
            return;
        }
    }
}

/// Answers `hello`, applies the switches, then waits for the UI thread.
async fn answer(ctx: &Ctx, call: Call) -> Result<Reply, Failure> {
    let (allow, control) = ctx.shared.gates();
    if call.is_hello() {
        return Ok(hello(allow, control));
    }
    if let Err(refused) = call.check_gate(allow, control) {
        tracing::info!(tool = call.name(), "AI agent tool call refused by a switch");
        return Err(refused);
    }
    tracing::info!(tool = call.name(), "AI agent tool call");
    let (reply, wait) = oneshot::channel();
    if ctx.jobs.send(Job { call, reply }).is_err() {
        return Err(Failure::new(
            ErrorCode::Unavailable,
            "Peeper is shutting down.",
        ));
    }
    (ctx.repaint)();
    match tokio::time::timeout(CALL_TIMEOUT, wait).await {
        Ok(Ok(result)) => result,
        Ok(Err(_)) => Err(Failure::new(
            ErrorCode::Internal,
            "Peeper dropped the request.",
        )),
        Err(_) => Err(Failure::new(
            ErrorCode::Timeout,
            "Peeper did not answer in time. Its window may be busy; try again.",
        )),
    }
}

fn hello(allowed: bool, control: bool) -> Reply {
    Reply::Hello {
        app_version: env!("CARGO_PKG_VERSION").to_owned(),
        protocol: PROTOCOL,
        allowed,
        control,
    }
}

// ---------------------------------------------------------------------------------------------
// The handler (UI thread)

/// What a call needs done. Built from the state alone, so it can be tested without a window.
#[derive(Debug)]
enum Plan {
    /// Answer now.
    Now(Result<Reply, Failure>),
    /// Run these messages, answer with `reply`, then send `later` after its delay.
    Act {
        msgs: Vec<Msg>,
        reply: Reply,
        later: Option<Box<(Duration, Msg)>>,
    },
    Layout {
        grid: Option<Grid>,
        page: Option<usize>,
    },
    Snapshot(DeviceId),
    Alarms {
        alarms: Vec<AlarmInfo>,
        /// `(index into alarms, device, alarm)` of the pictures to fetch.
        pictures: Vec<(usize, DeviceId, AlarmId)>,
    },
}

fn done(message: impl Into<String>) -> Reply {
    Reply::Done {
        message: message.into(),
    }
}

fn fail(code: ErrorCode, message: impl Into<String>) -> Plan {
    Plan::Now(Err(Failure::new(code, message)))
}

/// Runs one call on the UI thread. The answer goes to the agent, possibly later.
pub fn handle(app: &mut CamDeckApp, job: Job) {
    let Job { call, reply } = job;
    // The switches in the settings are the truth; the endpoint's copy may be a frame old.
    if let Err(refused) =
        call.check_gate(app.state.settings.mcp_allow, app.state.settings.mcp_control)
    {
        let _ = reply.send(Err(refused));
        return;
    }
    match plan(&app.state, &app.rt.tiles, call) {
        Plan::Now(result) => {
            let _ = reply.send(result);
        }
        Plan::Act {
            msgs,
            reply: answer,
            later,
        } => {
            app.dispatch(msgs);
            if let Some(after) = later {
                let (delay, msg) = *after;
                app.rt.post_after(delay, msg);
            }
            let _ = reply.send(Ok(answer));
        }
        Plan::Layout { grid, page } => {
            let _ = reply.send(run_layout(app, grid, page));
        }
        Plan::Snapshot(id) => match app.rt.tiles.handles.get(&id).cloned() {
            None => {
                let _ = reply.send(Err(Failure::new(
                    ErrorCode::Unavailable,
                    "That camera is not running, so there is no picture to take.",
                )));
            }
            Some(tile) => {
                app.rt.handle.spawn(async move {
                    let result = match tile.snapshot_jpeg().await {
                        Ok(jpeg) => Ok(Reply::Image {
                            mime: "image/jpeg".to_owned(),
                            base64: B64.encode(jpeg),
                        }),
                        Err(e) => Err(Failure::new(
                            ErrorCode::Unavailable,
                            format!(
                                "No picture: {}.",
                                crate::i18n::error_kind_in(crate::i18n::Lang::En, &e)
                            ),
                        )),
                    };
                    let _ = reply.send(result);
                });
            }
        },
        Plan::Alarms { alarms, pictures } => {
            let sources: Vec<_> = pictures
                .into_iter()
                .map(|(index, dev, alarm)| (index, app.rt.cloud_device(&dev), alarm))
                .collect();
            if sources.is_empty() {
                let _ = reply.send(Ok(Reply::Alarms {
                    alarms,
                    pictures: Vec::new(),
                }));
                return;
            }
            app.rt.handle.spawn(async move {
                let mut pictures = Vec::new();
                for (index, device, alarm) in sources {
                    let Some(events) = device.as_ref().and_then(|d| d.events()) else {
                        continue;
                    };
                    // A picture that cannot be fetched is left out; the alarm itself still counts.
                    if let Ok(image) = events.picture(&alarm).await
                        && image.bytes.len() <= MAX_PICTURE_BYTES
                    {
                        pictures.push(AlarmPicture {
                            index,
                            mime: image.mime.to_owned(),
                            base64: B64.encode(&image.bytes),
                        });
                    }
                }
                let _ = reply.send(Ok(Reply::Alarms { alarms, pictures }));
            });
        }
    }
}

fn run_layout(
    app: &mut CamDeckApp,
    grid: Option<Grid>,
    page: Option<usize>,
) -> Result<Reply, Failure> {
    if let Some(grid) = grid {
        app.dispatch(vec![Msg::SetGrid(grid)]);
    }
    if let Some(page) = page {
        let pages = app.state.layout.pages.len();
        if page == 0 || page > pages {
            return Err(Failure::new(
                ErrorCode::Invalid,
                format!("Page must be from 1 to {pages}."),
            ));
        }
        app.dispatch(crate::ui::page_steps(app.state.page, page - 1));
    }
    Ok(done(format!(
        "Showing page {} of {} with {} tiles per page.",
        app.state.page + 1,
        app.state.layout.pages.len(),
        app.state.layout.grid.tiles()
    )))
}

fn plan(state: &AppState, tiles: &dyn TileSource, call: Call) -> Plan {
    match call {
        Call::Hello { .. } => Plan::Now(Ok(hello(
            state.settings.mcp_allow,
            state.settings.mcp_control,
        ))),
        Call::AppStatus => Plan::Now(Ok(Reply::Status(status(state)))),
        Call::ListCameras => Plan::Now(Ok(Reply::Cameras {
            cameras: state
                .cameras
                .iter()
                .map(|c| camera_info(state, tiles, &c.id))
                .collect(),
        })),
        Call::Snapshot { camera } => match resolve(state, &camera) {
            Ok(id) => Plan::Snapshot(id),
            Err(f) => Plan::Now(Err(f)),
        },
        Call::RecentAlarms { limit, pictures } => alarms(state, limit, pictures),
        Call::FocusCamera { camera } => {
            let id = match resolve(state, &camera) {
                Ok(id) => id,
                Err(f) => return Plan::Now(Err(f)),
            };
            if crate::ui::page_of(&state.layout, &id).is_none() {
                return fail(
                    ErrorCode::Unavailable,
                    "That camera is not on any page of the main window.",
                );
            }
            Plan::Act {
                msgs: vec![Msg::ToastActivated(id)],
                reply: done("The camera's page is open."),
                later: None,
            }
        }
        Call::SetLayout { grid, page } => {
            let grid = match grid {
                None => None,
                Some(1) => Some(Grid::G1),
                Some(4) => Some(Grid::G4),
                Some(9) => Some(Grid::G9),
                Some(16) => Some(Grid::G16),
                Some(_) => return fail(ErrorCode::Invalid, "Grid must be 1, 4, 9 or 16."),
            };
            if grid.is_none() && page.is_none() {
                return fail(ErrorCode::Invalid, "Give a grid, a page, or both.");
            }
            Plan::Layout {
                grid,
                page: page.map(|p| p as usize),
            }
        }
        Call::Recording { camera, on } => {
            let id = match resolve(state, &camera) {
                Ok(id) => id,
                Err(f) => return Plan::Now(Err(f)),
            };
            let recording = state.recordings.contains_key(&id);
            if on == recording {
                let said = if on {
                    "Already recording."
                } else {
                    "Not recording."
                };
                return Plan::Now(Ok(done(said)));
            }
            if on && !is_live(state, &id) {
                return fail(
                    ErrorCode::Unavailable,
                    "That camera is not live, so it cannot record now.",
                );
            }
            Plan::Act {
                msgs: vec![Msg::ToggleRecord(id)],
                reply: done(if on {
                    "Recording is starting."
                } else {
                    "Recording is stopping."
                }),
                later: None,
            }
        }
        Call::GetEco => Plan::Now(Ok(Reply::Eco {
            on: state.settings.eco,
        })),
        Call::SetEco { on } => Plan::Act {
            msgs: vec![Msg::SetEco(on)],
            reply: Reply::Eco { on },
            later: None,
        },
        Call::SetDetection { camera, on } => {
            let id = match resolve(state, &camera) {
                Ok(id) => id,
                Err(f) => return Plan::Now(Err(f)),
            };
            let mut cam = state.settings.detection.camera(&id);
            cam.mode = match (on, cam.mode) {
                (false, _) => DetectMode::Off,
                (true, DetectMode::Off) => DetectMode::Objects,
                (true, keep) => keep,
            };
            let mut text = format!(
                "Detection is {} for this camera.",
                if on { "on" } else { "off" }
            );
            if on && !state.settings.detection.enabled {
                text.push_str(
                    " Local detection is switched off in Settings, so it will not run yet.",
                );
            }
            Plan::Act {
                msgs: vec![Msg::SetCameraDetection(id, cam)],
                reply: done(text),
                later: None,
            }
        }
        Call::PtzMove {
            camera,
            pan,
            tilt,
            zoom,
            duration_ms,
        } => {
            let id = match resolve(state, &camera) {
                Ok(id) => id,
                Err(f) => return Plan::Now(Err(f)),
            };
            let caps = tiles.capabilities(&id).and_then(|c| c.ptz);
            if !caps.is_some_and(|p| p.continuous) {
                return fail(
                    ErrorCode::Unsupported,
                    "That camera cannot pan, tilt or zoom.",
                );
            }
            let v = camdeck_core::traits::PtzVelocity::clamped(pan, tilt, zoom);
            if v.pan == 0.0 && v.tilt == 0.0 && v.zoom == 0.0 {
                return fail(
                    ErrorCode::Invalid,
                    "Give a pan, tilt or zoom that is not zero.",
                );
            }
            let ms = duration_ms.clamp(50, MAX_PTZ_MS);
            Plan::Act {
                msgs: vec![Msg::Ptz(id.clone(), PtzCmd::Move(v))],
                reply: done(format!("Moving for {ms} ms, then stopping.")),
                later: Some(Box::new((
                    Duration::from_millis(u64::from(ms)),
                    Msg::Ptz(id, PtzCmd::Stop),
                ))),
            }
        }
        Call::PtzGoto { camera, preset } => {
            let id = match resolve(state, &camera) {
                Ok(id) => id,
                Err(f) => return Plan::Now(Err(f)),
            };
            if !tiles
                .capabilities(&id)
                .and_then(|c| c.ptz)
                .is_some_and(|p| p.presets)
            {
                return fail(ErrorCode::Unsupported, "That camera has no PTZ presets.");
            }
            let known = state.presets.get(&id).map_or(&[][..], Vec::as_slice);
            let want = preset.trim();
            match known.iter().find(|p| p.name.eq_ignore_ascii_case(want)) {
                Some(p) => Plan::Act {
                    msgs: vec![Msg::Ptz(id, PtzCmd::Goto(p.id.clone()))],
                    reply: done(format!("Moving to the preset \"{}\".", p.name)),
                    later: None,
                },
                None => fail(
                    ErrorCode::NotFound,
                    "No preset has that name. list_cameras shows the presets of each camera.",
                ),
            }
        }
        Call::UpdateStatus => Plan::Now(Ok(Reply::Update(update_info(&state.update)))),
    }
}

/// The camera an agent means: by its opaque id, else by a display name that is unique.
fn resolve(state: &AppState, wanted: &str) -> Result<DeviceId, Failure> {
    let wanted = wanted.trim();
    if let Some(c) = state
        .cameras
        .iter()
        .find(|c| camera_id(c.id.as_str()) == wanted)
    {
        return Ok(c.id.clone());
    }
    let mut named = state
        .cameras
        .iter()
        .filter(|c| state.display_name(&c.id).eq_ignore_ascii_case(wanted));
    match (named.next(), named.next()) {
        (Some(c), None) => Ok(c.id.clone()),
        (Some(_), Some(_)) => Err(Failure::new(
            ErrorCode::Invalid,
            "Several cameras have that name. Use the id from list_cameras.",
        )),
        _ => Err(Failure::new(
            ErrorCode::NotFound,
            "No camera has that id or name. list_cameras shows the ids.",
        )),
    }
}

fn is_live(state: &AppState, id: &DeviceId) -> bool {
    state
        .tiles
        .get(id)
        .is_some_and(|v| matches!(v.state, StateKind::Live | StateKind::Refreshing))
}

fn status(state: &AppState) -> AppStatus {
    AppStatus {
        app: crate::brand::APP_NAME.to_owned(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
        eco: state.settings.eco,
        cameras_total: state.cameras.len(),
        cameras_live: state
            .cameras
            .iter()
            .filter(|c| is_live(state, &c.id))
            .count(),
        recording: state.recordings.len(),
        grid: u32::try_from(state.layout.grid.tiles()).unwrap_or(0),
        page: state.page + 1,
        pages: state.layout.pages.len(),
        agents: state.mcp_agents,
        control: state.settings.mcp_control,
    }
}

fn camera_info(state: &AppState, tiles: &dyn TileSource, id: &DeviceId) -> CameraInfo {
    let tile = state.tiles.get(id).map(|v| v.state);
    let ptz = tiles.capabilities(id).and_then(|c| c.ptz);
    CameraInfo {
        id: camera_id(id.as_str()),
        name: state.display_name(id),
        state: match tile {
            Some(StateKind::Live | StateKind::Refreshing) => "live",
            Some(StateKind::Opening) => "connecting",
            Some(StateKind::Reconnecting) => "reconnecting",
            Some(StateKind::AuthFailed | StateKind::SecretStoreUnavailable) => "sign_in_needed",
            Some(StateKind::ProviderUnavailable | StateKind::DeviceLost) => "unavailable",
            Some(StateKind::Paused) => "paused",
            Some(StateKind::Closed) | None => "stopped",
        }
        .to_owned(),
        recording: state.recordings.contains_key(id),
        detection: match state.settings.detection.camera(id).mode {
            DetectMode::Off => "off",
            DetectMode::Motion => "motion",
            DetectMode::Objects => "objects",
        }
        .to_owned(),
        ptz: ptz.is_some_and(|p| p.continuous || p.presets),
        presets: if ptz.is_some_and(|p| p.presets) {
            state
                .presets
                .get(id)
                .map(|list| list.iter().map(|p| p.name.clone()).collect())
                .unwrap_or_default()
        } else {
            Vec::new()
        },
        page: crate::ui::page_of(&state.layout, id).map(|p| p + 1),
    }
}

fn alarms(state: &AppState, limit: u32, pictures: bool) -> Plan {
    let limit = limit.clamp(1, 50) as usize;
    let mut infos = Vec::new();
    let mut wanted = Vec::new();
    // Newest first, as the notification centre keeps them.
    for (index, a) in state.notifications.alarms.iter().take(limit).enumerate() {
        infos.push(AlarmInfo {
            camera_id: state.camera(&a.device_id).map(|c| camera_id(c.id.as_str())),
            camera: state.display_name(&a.device_id),
            kind: a.kind.as_str().to_owned(),
            at: rfc3339(a.at),
            has_picture: a.has_picture,
            read: a.read,
        });
        if pictures && a.has_picture && wanted.len() < MAX_PICTURES {
            wanted.push((index, a.device_id.clone(), a.id.clone()));
        }
    }
    Plan::Alarms {
        alarms: infos,
        pictures: wanted,
    }
}

fn rfc3339(at: SystemTime) -> String {
    OffsetDateTime::from(at)
        .format(&Rfc3339)
        .unwrap_or_else(|_| String::from("unknown"))
}

fn update_info(status: &UpdateStatus) -> UpdateInfo {
    let (state, available) = match status {
        UpdateStatus::Idle => ("idle", None),
        UpdateStatus::Checking => ("checking", None),
        UpdateStatus::UpToDate => ("up_to_date", None),
        UpdateStatus::NoReleases => ("no_releases", None),
        UpdateStatus::Available(r) => ("available", Some(r.version.to_string())),
        UpdateStatus::Downloading(r) => ("downloading", Some(r.version.to_string())),
        UpdateStatus::Installing => ("installing", None),
        UpdateStatus::Failed(_) => ("failed", None),
    };
    UpdateInfo {
        state: state.to_owned(),
        current: env!("CARGO_PKG_VERSION").to_owned(),
        available,
    }
}

/// The pipe name for this data directory (see [`camdeck_mcp_proto::pipe_name`]).
pub fn pipe_name(dir: &camdeck_config::paths::DataDir) -> String {
    camdeck_mcp_proto::pipe_name(&dir.canonical_hash16())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use camdeck_config::model::Config;
    use camdeck_config::paths::DataDir;
    use camdeck_core::caps::{Capabilities, PtzCaps};
    use camdeck_core::frame::{DecodedFrame, TileSize};
    use camdeck_core::ids::{PresetId, PresetKey, ProviderId};
    use camdeck_core::traits::Preset;
    use camdeck_mcp_proto::Outcome;
    use camdeck_media::path::TileView;
    use tokio::net::windows::named_pipe::ClientOptions;

    use super::*;

    /// Tiles that report one fixed capability set.
    struct Fake(Option<Capabilities>);

    impl TileSource for Fake {
        fn view(&self, _id: &DeviceId) -> Option<TileView> {
            None
        }
        fn take_frame(&self, _id: &DeviceId) -> Option<DecodedFrame> {
            None
        }
        fn set_visible(&self, _id: &DeviceId, _visible: bool) {}
        fn set_target(&self, _id: &DeviceId, _size: TileSize) {}
        fn capabilities(&self, _id: &DeviceId) -> Option<Capabilities> {
            self.0.clone()
        }
    }

    fn ptz_caps() -> Fake {
        Fake(Some(Capabilities {
            ptz: Some(PtzCaps {
                continuous: true,
                presets: true,
                ..PtzCaps::default()
            }),
            ..Capabilities::default()
        }))
    }

    fn no_ptz() -> Fake {
        Fake(Some(Capabilities::default()))
    }

    fn dev() -> DeviceId {
        DeviceId::lan("SERIAL-0001")
    }

    fn state() -> AppState {
        let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
        let mut cfg = Config::default();
        cfg.camera.push(camdeck_config::model::CameraConfig::new(
            dev(),
            "Gate",
            ProviderId::lan(),
            PresetKey::new("generic"),
            "192.0.2.10",
        ));
        let mut st = AppState::new(&dir, &cfg, Default::default());
        st.settings.mcp_allow = true;
        st.settings.mcp_control = true;
        st
    }

    fn live(st: &mut AppState) {
        st.tiles.insert(
            dev(),
            TileView {
                state: StateKind::Live,
                path: None,
                hint: None,
                stream: camdeck_core::caps::StreamId::Main,
            },
        );
    }

    fn id() -> String {
        camera_id(dev().as_str())
    }

    #[test]
    fn the_camera_list_shows_names_and_opaque_ids_but_no_serial_or_address() {
        let mut st = state();
        live(&mut st);
        st.presets.insert(
            dev(),
            vec![Preset {
                id: PresetId::new("1"),
                name: "Door".into(),
            }],
        );
        let Plan::Now(Ok(Reply::Cameras { cameras })) = plan(&st, &ptz_caps(), Call::ListCameras)
        else {
            panic!("expected cameras");
        };
        assert_eq!(cameras.len(), 1);
        let c = &cameras[0];
        assert_eq!((c.name.as_str(), c.state.as_str()), ("Gate", "live"));
        assert!(c.ptz && c.presets == ["Door"]);
        assert_eq!(c.id, id());
        let json = serde_json::to_string(&cameras).unwrap();
        assert!(!json.contains("SERIAL-0001"), "{json}");
        assert!(!json.contains("192.0.2.10"), "{json}");
    }

    #[test]
    fn a_camera_can_be_named_by_id_or_by_a_unique_display_name() {
        let st = state();
        assert_eq!(resolve(&st, &id()).unwrap(), dev());
        assert_eq!(resolve(&st, " gate ").unwrap(), dev());
        assert_eq!(
            resolve(&st, "nobody").unwrap_err().code,
            ErrorCode::NotFound
        );
        // The internal id is not a name an agent may use.
        assert!(resolve(&st, dev().as_str()).is_err());
    }

    #[test]
    fn status_counts_cameras_and_reports_the_switches() {
        let mut st = state();
        live(&mut st);
        st.mcp_agents = 2;
        let Plan::Now(Ok(Reply::Status(s))) = plan(&st, &no_ptz(), Call::AppStatus) else {
            panic!("expected a status");
        };
        assert_eq!((s.cameras_total, s.cameras_live, s.agents), (1, 1, 2));
        assert!(s.control && !s.eco);
        assert_eq!(s.version, env!("CARGO_PKG_VERSION"));
    }

    #[test]
    fn recording_only_starts_on_a_live_camera_and_is_idempotent() {
        let mut st = state();
        let start = |st: &AppState| {
            plan(
                st,
                &no_ptz(),
                Call::Recording {
                    camera: id(),
                    on: true,
                },
            )
        };
        let Plan::Now(Err(f)) = start(&st) else {
            panic!("a stopped camera cannot record");
        };
        assert_eq!(f.code, ErrorCode::Unavailable);
        live(&mut st);
        assert!(matches!(start(&st), Plan::Act { .. }));
        st.recordings.insert(dev(), std::time::Instant::now());
        assert!(matches!(start(&st), Plan::Now(Ok(Reply::Done { .. }))));
        let stop = plan(
            &st,
            &no_ptz(),
            Call::Recording {
                camera: id(),
                on: false,
            },
        );
        assert!(matches!(stop, Plan::Act { .. }));
    }

    #[test]
    fn ptz_needs_a_ptz_camera_a_real_move_and_is_bounded() {
        let st = state();
        let mv = |pan: f32, ms: u32| Call::PtzMove {
            camera: id(),
            pan,
            tilt: 0.0,
            zoom: 0.0,
            duration_ms: ms,
        };
        let Plan::Now(Err(f)) = plan(&st, &no_ptz(), mv(1.0, 500)) else {
            panic!("no ptz");
        };
        assert_eq!(f.code, ErrorCode::Unsupported);
        let Plan::Now(Err(f)) = plan(&st, &ptz_caps(), mv(0.0, 500)) else {
            panic!("still move");
        };
        assert_eq!(f.code, ErrorCode::Invalid);
        let Plan::Act { msgs, later, .. } = plan(&st, &ptz_caps(), mv(9.0, 999_999)) else {
            panic!("a move");
        };
        let [Msg::Ptz(_, PtzCmd::Move(v))] = msgs.as_slice() else {
            panic!("one move message");
        };
        assert_eq!(v.pan, 1.0, "the speed is clamped");
        let (delay, stop) = *later.unwrap();
        assert_eq!(delay, Duration::from_millis(u64::from(MAX_PTZ_MS)));
        assert!(
            matches!(stop, Msg::Ptz(_, PtzCmd::Stop)),
            "it always stops again"
        );
    }

    #[test]
    fn a_preset_is_found_by_name_and_an_unknown_one_is_refused() {
        let mut st = state();
        st.presets.insert(
            dev(),
            vec![Preset {
                id: PresetId::new("7"),
                name: "Door".into(),
            }],
        );
        let goto = |name: &str| Call::PtzGoto {
            camera: id(),
            preset: name.into(),
        };
        let Plan::Act { msgs, .. } = plan(&st, &ptz_caps(), goto("door")) else {
            panic!("goto");
        };
        let [Msg::Ptz(to, PtzCmd::Goto(p))] = msgs.as_slice() else {
            panic!("one goto");
        };
        assert_eq!((to, p.as_str()), (&dev(), "7"));
        let Plan::Now(Err(f)) = plan(&st, &ptz_caps(), goto("Roof")) else {
            panic!("unknown preset");
        };
        assert_eq!(f.code, ErrorCode::NotFound);
        let Plan::Now(Err(f)) = plan(&st, &no_ptz(), goto("Door")) else {
            panic!("no presets");
        };
        assert_eq!(f.code, ErrorCode::Unsupported);
    }

    #[test]
    fn detection_on_picks_objects_unless_a_mode_is_already_chosen() {
        let mut st = state();
        let set = |st: &AppState, on| plan(st, &no_ptz(), Call::SetDetection { camera: id(), on });
        let Plan::Act { msgs, .. } = set(&st, true) else {
            panic!("on");
        };
        let [Msg::SetCameraDetection(_, cam)] = msgs.as_slice() else {
            panic!("one message");
        };
        assert_eq!(cam.mode, DetectMode::Objects);
        let mut chosen = st.settings.detection.camera(&dev());
        chosen.mode = DetectMode::Motion;
        st.settings.detection.set_camera(&dev(), chosen);
        let Plan::Act { msgs, .. } = set(&st, true) else {
            panic!("on again");
        };
        let [Msg::SetCameraDetection(_, cam)] = msgs.as_slice() else {
            panic!("one message");
        };
        assert_eq!(cam.mode, DetectMode::Motion, "the chosen mode stays");
        let Plan::Act { msgs, .. } = set(&st, false) else {
            panic!("off");
        };
        let [Msg::SetCameraDetection(_, cam)] = msgs.as_slice() else {
            panic!("one message");
        };
        assert_eq!(cam.mode, DetectMode::Off);
    }

    #[test]
    fn layout_arguments_are_checked() {
        let st = state();
        let layout = |grid, page| Call::SetLayout { grid, page };
        assert!(matches!(
            plan(&st, &no_ptz(), layout(Some(5), None)),
            Plan::Now(Err(_))
        ));
        assert!(matches!(
            plan(&st, &no_ptz(), layout(None, None)),
            Plan::Now(Err(_))
        ));
        assert!(matches!(
            plan(&st, &no_ptz(), layout(Some(9), Some(1))),
            Plan::Layout {
                grid: Some(Grid::G9),
                page: Some(1)
            }
        ));
    }

    #[test]
    fn alarms_are_capped_and_name_cameras_without_serials() {
        let mut st = state();
        for n in 0..60u64 {
            st.notifications.alarms.push(crate::state::AlarmView {
                id: AlarmId::new(format!("a{n}")),
                device_id: dev(),
                camera_name: "SERIAL-0001".into(),
                kind: camdeck_core::caps::EventKind::Person,
                at: SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000 - n),
                has_picture: true,
                read: false,
                detail: None,
            });
        }
        let Plan::Alarms { alarms, pictures } = alarms(&st, 500, true) else {
            panic!("alarms");
        };
        assert_eq!(alarms.len(), 50);
        assert_eq!(pictures.len(), MAX_PICTURES);
        assert!(alarms[0].at.ends_with('Z'), "{}", alarms[0].at);
        let json = serde_json::to_string(&alarms).unwrap();
        assert!(!json.contains("SERIAL-0001"), "{json}");
        let Plan::Alarms { pictures, .. } = super::alarms(&st, 10, false) else {
            panic!("alarms");
        };
        assert!(pictures.is_empty());
    }

    // ---- the endpoint ----------------------------------------------------------------------

    fn ctx(allow: bool, control: bool) -> (Arc<Ctx>, Receiver<Job>) {
        let (tx, rx) = std::sync::mpsc::channel();
        let shared = Arc::new(Shared::default());
        shared.set_gates(allow, control);
        let ctx = Arc::new(Ctx {
            shared,
            jobs: tx,
            repaint: Arc::new(|| {}),
        });
        (ctx, rx)
    }

    /// Plays the UI thread: answers every job with `Done`.
    fn answer_jobs(rx: Receiver<Job>) {
        std::thread::spawn(move || {
            while let Ok(job) = rx.recv() {
                let _ = job.reply.send(Ok(done(format!("ran {}", job.call.name()))));
            }
        });
    }

    async fn ask<W, R>(w: &mut W, r: &mut BufReader<R>, id: u64, call: Call) -> Response
    where
        W: AsyncWrite + Unpin,
        R: AsyncRead + Unpin,
    {
        write_frame(w, &Request { id, call }).await.unwrap();
        read_frame(r).await.unwrap().unwrap()
    }

    fn pair() -> (
        tokio::io::WriteHalf<tokio::io::DuplexStream>,
        BufReader<tokio::io::ReadHalf<tokio::io::DuplexStream>>,
        tokio::io::DuplexStream,
    ) {
        let (client, server) = tokio::io::duplex(1 << 16);
        let (r, w) = tokio::io::split(client);
        (w, BufReader::new(r), server)
    }

    fn outcome(r: Response) -> Result<Reply, Failure> {
        r.into_result()
    }

    #[tokio::test]
    async fn while_access_is_off_only_hello_is_answered() {
        let (ctx, rx) = ctx(false, false);
        answer_jobs(rx);
        let (mut w, mut r, server) = pair();
        let c = ctx.clone();
        tokio::spawn(async move { connection(server, &c).await });
        let hello = Call::Hello {
            client: "t".into(),
            protocol: PROTOCOL,
        };
        let got = outcome(ask(&mut w, &mut r, 1, hello).await).unwrap();
        assert!(matches!(
            got,
            Reply::Hello {
                allowed: false,
                control: false,
                ..
            }
        ));
        for call in [
            Call::AppStatus,
            Call::ListCameras,
            Call::GetEco,
            Call::UpdateStatus,
        ] {
            let f = outcome(ask(&mut w, &mut r, 2, call).await).unwrap_err();
            assert_eq!(f.code, ErrorCode::Disabled);
        }
    }

    #[tokio::test]
    async fn actions_need_the_second_switch() {
        let (ctx, rx) = ctx(true, false);
        answer_jobs(rx);
        let (mut w, mut r, server) = pair();
        let c = ctx.clone();
        tokio::spawn(async move { connection(server, &c).await });
        let read = outcome(ask(&mut w, &mut r, 1, Call::GetEco).await);
        assert!(read.is_ok(), "reads pass with the first switch: {read:?}");
        let f = outcome(ask(&mut w, &mut r, 2, Call::SetEco { on: true }).await).unwrap_err();
        assert_eq!(f.code, ErrorCode::ControlDisabled);
        // Turning the switch on takes effect for the next call on the same connection.
        ctx.shared.set_gates(true, true);
        let ok = outcome(ask(&mut w, &mut r, 3, Call::SetEco { on: true }).await);
        assert!(ok.is_ok(), "{ok:?}");
        // And off again, even mid-connection.
        ctx.shared.set_gates(false, false);
        let f = outcome(ask(&mut w, &mut r, 4, Call::GetEco).await).unwrap_err();
        assert_eq!(f.code, ErrorCode::Disabled);
    }

    #[tokio::test]
    async fn control_without_access_is_not_control() {
        let shared = Shared::default();
        shared.set_gates(false, true);
        assert_eq!(shared.gates(), (false, false));
    }

    #[tokio::test]
    async fn the_agent_count_follows_the_connections() {
        let (ctx, rx) = ctx(true, false);
        answer_jobs(rx);
        let name = format!(
            r"\\.\pipe\peeper-mcp-test-{}",
            uuid::Uuid::new_v4().simple()
        );
        tokio::spawn(serve(name.clone(), ctx.clone()));
        let mut client = loop {
            match ClientOptions::new().open(&name) {
                Ok(c) => break c,
                Err(_) => tokio::time::sleep(Duration::from_millis(10)).await,
            }
        };
        let (r, mut w) = tokio::io::split(&mut client);
        let mut r = BufReader::new(r);
        let got = outcome(ask(&mut w, &mut r, 1, Call::GetEco).await).unwrap();
        assert_eq!(got, done("ran get_eco_mode"));
        assert_eq!(ctx.shared.agents(), 1);
        drop((r, w));
        drop(client);
        for _ in 0..100 {
            if ctx.shared.agents() == 0 {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("the agent never left the count");
    }

    #[tokio::test]
    async fn nonsense_on_the_pipe_ends_the_connection_without_a_reply() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let (ctx, _rx) = ctx(true, true);
        let (client, server) = tokio::io::duplex(1 << 16);
        let c = ctx.clone();
        let task = tokio::spawn(async move { connection(server, &c).await });
        let (mut r, mut w) = tokio::io::split(client);
        w.write_all(b"{not json}\n").await.unwrap();
        let mut rest = Vec::new();
        r.read_to_end(&mut rest).await.unwrap();
        assert!(rest.is_empty());
        task.await.unwrap();
    }

    #[test]
    fn the_pipe_belongs_to_the_data_directory() {
        let a = DataDir::resolve(Some("E:\\one".into()), Path::new("."));
        let b = DataDir::resolve(Some("E:\\two".into()), Path::new("."));
        assert_ne!(pipe_name(&a), pipe_name(&b));
        assert!(pipe_name(&a).starts_with(r"\\.\pipe\peeper-mcp-"));
        assert!(!pipe_name(&a).contains("one"), "no path in the name");
    }

    #[test]
    fn the_update_state_is_reported_in_words() {
        let u = update_info(&UpdateStatus::UpToDate);
        assert_eq!(u.state, "up_to_date");
        assert_eq!(u.current, env!("CARGO_PKG_VERSION"));
        assert!(u.available.is_none());
    }

    #[test]
    fn a_failed_outcome_serialises_with_its_code() {
        let r = Response::err(1, Failure::new(ErrorCode::NotFound, "x"));
        assert!(matches!(r.outcome, Outcome::Err { .. }));
    }
}
