//! eframe App implementation.
//!
//! Each frame: shell events and background results become [`Msg`]s, tile state changes
//! become [`Msg::TileUpdate`], the UI adds its own, the reducer turns them into effects and
//! [`apply`] executes them. Tiles start on the first frame; bridges after the first painted
//! frame so the window appears before any bridge process launches.
//!
//! At startup the composition root offers the Studio import once with
//! [`CamDeckApp::offer_import`]. Dialog services are passed explicitly per frame via
//! [`ui::DialogContext`].

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use eframe::egui;

use camdeck_config::paths::DataDir;
use camdeck_core::ids::DeviceId;
use camdeck_core::traits::Discovery;

use crate::eco;
use crate::i18n;
use crate::single_instance::{Guard, ShellEvent};
use crate::state::{AppState, Msg, update};
use crate::tray::{self, CloseAction, CloseRequest, MenuLabels, TrayIcon, TrayOutcome};
use crate::ui::{self, DialogContext, UiState, bridges, import};
use crate::wiring::{Runtime, apply};

/// `Msg::OpenImport` on first start: a Studio profile is found under `roots` and no import
/// was recorded in `dir` yet.
pub fn first_start_dialog(roots: &[PathBuf], dir: &DataDir) -> Option<Msg> {
    import::should_offer(roots, dir).map(|_| Msg::OpenImport)
}

/// Startup progress across the first frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// Nothing started yet.
    Skeleton,
    /// Tiles started; bridges start on the next frame.
    TilesStarted,
    Running,
}

pub struct CamDeckApp {
    pub state: AppState,
    pub rt: Runtime,
    pub ui: UiState,
    discovery: Option<Arc<dyn Discovery>>,
    bridge_states: bridges::StateLookup,
    /// Keeps the tokio runtime alive for the lifetime of the window.
    _tokio: Option<tokio::runtime::Runtime>,
    shell: Option<Guard>,
    exe_dir: PathBuf,
    phase: Phase,
    /// When Eco trims the working set (ADR-0034).
    trimmer: eco::Trimmer,
    /// The AI agent link (ADR-0038): idle until [`Self::start_mcp`].
    pub(crate) mcp: crate::mcp::Mcp,
    /// The loopback HTTP server for AI apps (ADR-0047): idle until [`Self::start_mcp`].
    mcp_http: crate::mcp_http::HttpHost,
    /// How many token regenerations were already carried out.
    mcp_http_epoch_seen: u64,
    /// How the last token replacement ended, until the next frame shows its toast.
    mcp_http_regenerated: Option<bool>,
    /// A tool call panicked: agents are refused and the HTTP server stays off until restart.
    mcp_broken: bool,
    mcp_pending: HashMap<u64, PendingMcp>,
    mcp_session_allows: HashSet<u64>,
    mcp_next_prompt: u64,
    /// Windows notification-area icon; `None` in headless tests or if creation failed.
    tray: Option<TrayIcon>,
    /// True once a tray icon is attached; without one the window never hides to the tray.
    tray_available: bool,
    /// True while the window is hidden in the notification area.
    hidden_to_tray: Arc<AtomicBool>,
    /// True once the window was seen minimised while hidden to the tray, so a later
    /// "not minimised" means the user brought it back rather than the hide not having landed yet.
    seen_minimized: bool,
    /// True once an explicit quit (tray menu, update installer, perf report) was requested.
    explicit_quit: Arc<AtomicBool>,
}

struct PendingMcp {
    job: crate::mcp::Job,
    deadline: Instant,
}

impl CamDeckApp {
    pub fn new(
        state: AppState,
        rt: Runtime,
        discovery: Option<Arc<dyn Discovery>>,
        tokio: Option<tokio::runtime::Runtime>,
        shell: Option<Guard>,
        exe_dir: PathBuf,
    ) -> CamDeckApp {
        let bridge_states = rt.bridge_states();
        rt.eco
            .store(state.settings.eco, std::sync::atomic::Ordering::Relaxed);
        CamDeckApp {
            state,
            rt,
            ui: UiState::default(),
            discovery,
            bridge_states,
            _tokio: tokio,
            shell,
            exe_dir,
            phase: Phase::Skeleton,
            trimmer: eco::Trimmer::default(),
            mcp: crate::mcp::Mcp::default(),
            mcp_http: crate::mcp_http::HttpHost::default(),
            mcp_http_epoch_seen: 0,
            mcp_http_regenerated: None,
            mcp_broken: false,
            mcp_pending: HashMap::new(),
            mcp_session_allows: HashSet::new(),
            mcp_next_prompt: 0,
            tray: None,
            tray_available: false,
            hidden_to_tray: Arc::new(AtomicBool::new(false)),
            seen_minimized: false,
            explicit_quit: Arc::new(AtomicBool::new(false)),
        }
        .with_mcp_gates()
    }

    /// Attaches the Windows notification-area icon owned by this app.
    pub fn attach_tray(&mut self, tray: TrayIcon) {
        self.tray = Some(tray);
        self.tray_available = true;
        self.sync_tray_labels();
    }

    /// Shares the hidden-to-tray and explicit-quit flags with `main`'s repaint/activate/quit hooks.
    pub fn set_tray_flags(
        &mut self,
        hidden_to_tray: Arc<AtomicBool>,
        explicit_quit: Arc<AtomicBool>,
    ) {
        self.hidden_to_tray = hidden_to_tray;
        self.explicit_quit = explicit_quit;
    }

    /// Requests an unconditional exit (bypasses "Close button keeps Peeper running in the tray").
    pub fn request_quit(&self, ctx: &egui::Context) {
        self.explicit_quit.store(true, Ordering::Release);
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        ctx.request_repaint();
    }

    fn sync_tray_labels(&self) {
        if let Some(tray) = &self.tray {
            tray.set_labels(MenuLabels::current(
                self.state.settings.notifications.enabled,
            ));
        }
    }

    fn with_mcp_gates(mut self) -> Self {
        self.sync_mcp_gates();
        self
    }

    /// Mirrors the switches to the AI agent link and to the HTTP server, which runs only while
    /// agent access is on and a port is set.
    fn sync_mcp_gates(&mut self) {
        self.mcp.shared.set_gates(
            self.state.settings.mcp_allow,
            self.state.settings.mcp_control,
        );
        if self.mcp_http_epoch_seen != self.state.mcp_http_epoch {
            self.mcp_http_epoch_seen = self.state.mcp_http_epoch;
            let saved = self.mcp_http.regenerate().is_ok();
            if !saved {
                tracing::warn!("a new MCP HTTP token could not be saved");
            }
            self.mcp_http_regenerated = Some(saved);
        }
        let settings = &self.state.settings;
        let want = (!self.mcp_broken && settings.mcp_allow && settings.mcp_http_port != 0)
            .then_some(settings.mcp_http_port);
        self.mcp_http.sync(want);
        self.state.mcp_http_status = if self.mcp_broken {
            crate::mcp_http::HttpStatus::Broken
        } else {
            self.mcp_http.status()
        };
    }

    /// Hands the HTTP server its connection to the app. Nothing listens until "Allow AI agents"
    /// is on. Call once, after the window's repaint hook is set.
    pub fn start_mcp(&mut self) {
        self.mcp_http.configure(crate::mcp_http::HostConfig {
            store: self.rt.store.clone(),
            repaint: self.rt.repaint.clone(),
            connector: self.mcp.connector(self.rt.repaint.clone()),
            log: crate::mcp_http::tracing_log(),
        });
        self.sync_mcp_gates();
    }

    /// Runs the tool calls AI agents sent since the last frame.
    fn serve_agents(&mut self) {
        let closed = self.mcp.take_closed_sessions();
        for session in closed {
            self.mcp_session_allows.remove(&session);
            let gone: Vec<_> = self
                .mcp_pending
                .iter()
                .filter_map(|(id, pending)| (pending.job.session == session).then_some(*id))
                .collect();
            for id in gone {
                self.mcp_pending.remove(&id);
                self.ui
                    .mcp_confirmation
                    .prompts
                    .retain(|prompt| prompt.id != id);
            }
        }
        let jobs = self.mcp.take_jobs();
        self.run_agent_jobs(jobs, crate::mcp::handle);
        self.state.mcp_agents = self.mcp.shared.agents();
    }

    /// Runs `jobs` with `run`, each guarded. After a panic the app may be half changed, so every
    /// later call is refused and the HTTP server is stopped (without waiting) until restart.
    fn run_agent_jobs(
        &mut self,
        jobs: Vec<crate::mcp::Job>,
        mut run: impl FnMut(&mut CamDeckApp, crate::mcp::Job),
    ) {
        let handle = self.rt.handle.clone();
        for job in jobs {
            if self.mcp_broken {
                crate::mcp::refuse(job);
                continue;
            }
            if let Err(failure) = job.call.check_gate(
                self.state.settings.mcp_allow,
                self.state.settings.mcp_control,
            ) {
                let _ = job.reply.send(Err(failure));
                continue;
            }
            let mode = self.state.settings.mcp_confirmation;
            let needs_prompt = crate::mcp::confirmation_required(mode, &job.call);
            if needs_prompt && !self.mcp_session_allows.contains(&job.session) {
                self.mcp_next_prompt = self.mcp_next_prompt.wrapping_add(1).max(1);
                self.ui
                    .mcp_confirmation
                    .prompts
                    .push(crate::ui::mcp_confirmation::Prompt {
                        id: self.mcp_next_prompt,
                        client: job.client.clone(),
                        action: crate::ui::mcp_confirmation::action(&job.call, &self.state),
                    });
                self.mcp_pending.insert(
                    self.mcp_next_prompt,
                    PendingMcp {
                        job,
                        deadline: Instant::now() + Duration::from_secs(60),
                    },
                );
                continue;
            }
            if crate::mcp::guarded(self, &handle, job, &mut run) {
                self.mcp_broken = true;
                self.sync_mcp_gates();
                for (_, pending) in self.mcp_pending.drain() {
                    crate::mcp::refuse(pending.job);
                }
                self.ui.mcp_confirmation.prompts.clear();
            }
        }
        self.expire_mcp_prompts();
    }

    fn expire_mcp_prompts(&mut self) {
        let now = Instant::now();
        let expired: Vec<_> = self
            .mcp_pending
            .iter()
            .filter_map(|(id, pending)| (pending.deadline <= now).then_some(*id))
            .collect();
        for id in expired {
            if let Some(pending) = self.mcp_pending.remove(&id) {
                let _ = pending.job.reply.send(Err(camdeck_mcp_proto::Failure::new(
                    camdeck_mcp_proto::ErrorCode::Timeout,
                    "The AI agent request timed out while waiting for confirmation.",
                )));
            }
            self.ui.mcp_confirmation.prompts.retain(|p| p.id != id);
        }
    }

    fn resolve_mcp_prompt(&mut self) {
        use crate::ui::mcp_confirmation::Choice;
        let Some((id, choice)) = self.ui.mcp_confirmation.choice.take() else {
            return;
        };
        self.ui.mcp_confirmation.prompts.retain(|p| p.id != id);
        let Some(pending) = self.mcp_pending.remove(&id) else {
            return;
        };
        if self.mcp_broken {
            crate::mcp::refuse(pending.job);
            return;
        }
        if let Err(failure) = pending.job.call.check_gate(
            self.state.settings.mcp_allow,
            self.state.settings.mcp_control,
        ) {
            let _ = pending.job.reply.send(Err(failure));
            return;
        }
        match choice {
            Choice::Deny => {
                let _ = pending.job.reply.send(Err(camdeck_mcp_proto::Failure::new(
                    camdeck_mcp_proto::ErrorCode::Disabled,
                    "The AI agent request was denied by the user.",
                )));
            }
            Choice::Session => {
                self.mcp_session_allows.insert(pending.job.session);
                self.execute_mcp_job(pending.job);
            }
            Choice::Once => self.execute_mcp_job(pending.job),
        }
    }

    fn execute_mcp_job(&mut self, job: crate::mcp::Job) {
        let handle = self.rt.handle.clone();
        if crate::mcp::guarded(self, &handle, job, crate::mcp::handle) {
            self.mcp_broken = true;
            self.sync_mcp_gates();
            for (_, pending) in self.mcp_pending.drain() {
                crate::mcp::refuse(pending.job);
            }
            self.ui.mcp_confirmation.prompts.clear();
        }
    }

    /// Borrows the explicit services context passed to dialog renderers.
    pub fn dialog_context(&self) -> DialogContext<'_> {
        DialogContext {
            data_dir: self.rt.data_dir(),
            store: &self.rt.store,
            discovery: self.discovery.as_ref(),
            runtime_handle: &self.rt.handle,
            bridges_root: &self.rt.bridges_root,
            bridge_states: &self.bridge_states,
            login_steps: &self.rt.login_steps,
        }
    }

    /// Opens the import dialog when [`first_start_dialog`] offers it.
    pub fn offer_import(&mut self, roots: &[PathBuf]) {
        if let Some(msg) = first_start_dialog(roots, self.rt.config.data_dir()) {
            self.dispatch(vec![msg]);
        }
    }

    fn startup(&mut self) {
        match self.phase {
            Phase::Skeleton => {
                self.rt.ffmpeg_ok = camdeck_media::ffmpeg_check::ffmpeg_available(&self.exe_dir);
                if !self.rt.ffmpeg_ok {
                    tracing::error!("FFmpeg DLLs are missing next to peeper.exe");
                }
                self.rt.sync_lan(&self.state);
                self.rt.start_all(&self.state);
                self.phase = Phase::TilesStarted;
            }
            Phase::TilesStarted => {
                self.rt.start_bridges(&self.state);
                self.after_start();
                self.phase = Phase::Running;
            }
            Phase::Running => {}
        }
    }

    /// Once the window is up: fixes a Run value that points at an old exe path, shows how the
    /// last update install went, and starts the update ticker.
    fn after_start(&mut self) {
        match crate::autostart::repair_with_options(
            &*self.rt.run_key,
            &self.rt.exe_path,
            self.state.settings.start_minimized,
        ) {
            crate::autostart::Repair::Fixed => {
                tracing::info!("start-up entry now points at this exe")
            }
            crate::autostart::Repair::Failed => tracing::warn!("could not fix the start-up entry"),
            _ => {}
        }
        let updates = crate::update::updates_dir(self.rt.data_dir().root());
        if let Some(report) = crate::update::helper::take_install_report(&updates) {
            // The helper has no log of its own; what went wrong there lands here.
            match &report.error {
                Some(error) => tracing::warn!(result = ?report.result, %error, "update helper"),
                None => tracing::info!(result = ?report.result, "update helper"),
            }
            self.dispatch(vec![Msg::UpdateInstalled(report)]);
        }
        crate::update::helper::clear_stale(&updates, crate::update::Version::current());
        self.rt.start_update_ticker();
        self.rt.start_preset_scheduler();
        // Sync on start: a signed-in account syncs without a click (ADR-0061).
        self.dispatch(vec![Msg::SyncStart]);
    }

    fn incoming(&mut self) -> Vec<Msg> {
        let mut msgs = Vec::new();
        if let Some(shell) = &self.shell {
            msgs.extend(shell.events().try_iter().map(|e| match e {
                ShellEvent::Activate => Msg::ShellActivate,
                // A tile waiting to reconnect retries now; live tiles ignore it.
                ShellEvent::Resumed | ShellEvent::NetworkChanged => Msg::Resumed,
            }));
        }
        msgs.extend(
            crate::notify_toast::take_pending_activations()
                .into_iter()
                .map(toast_activation),
        );
        msgs.extend(self.rt.drain_msgs());
        msgs.extend(self.rt.tiles.drain_updates());
        msgs.extend(self.rt.tiles.drain_names());
        msgs
    }

    pub(crate) fn dispatch(&mut self, msgs: Vec<Msg>) {
        for msg in msgs {
            for effect in update(&mut self.state, msg) {
                apply(effect, &self.state, &mut self.rt);
            }
        }
        self.rt
            .set_schedules_active(self.state.has_enabled_preset_schedule());
        crate::wiring::sync_ptz_observers(&self.state, &mut self.rt);
        self.rt.eco.store(
            self.state.settings.eco,
            std::sync::atomic::Ordering::Relaxed,
        );
        self.sync_mcp_gates();
        self.sync_tray_labels();
    }

    /// Handles a root-viewport close request: either hides to the tray or allows the app to quit.
    fn handle_close_request(&mut self, ctx: &egui::Context) {
        if !ctx.input(|i| i.viewport().close_requested()) {
            return;
        }
        let request = if self.explicit_quit.load(Ordering::Acquire) {
            CloseRequest::ExplicitQuit
        } else {
            CloseRequest::WindowClose
        };
        if tray::decide_close(
            self.state.settings.close_to_tray,
            self.tray_available,
            request,
        ) == CloseAction::HideToTray
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.hide_to_tray(ctx);
        }
    }

    fn hide_to_tray(&mut self, ctx: &egui::Context) {
        self.hidden_to_tray.store(true, Ordering::Release);
        self.seen_minimized = false;
        // A talk held from the keyboard or a gamepad would otherwise keep the mic open while
        // the window is gone; releasing a hold that is not there does nothing.
        let mut msgs = vec![Msg::TalkHold(None)];
        if let Some(id) = self.state.audio.on.clone() {
            msgs.push(Msg::StopAudio(id));
        }
        // Dismiss floating child viewports (dialogs, notification centre) so none stay on screen
        // and eframe's `is_viewport_or_descendant_visible` drops to false (rendering idles).
        if self.state.dialogs.open.is_some() {
            msgs.push(Msg::CloseDialog);
        }
        if self.state.notifications.open {
            msgs.push(Msg::CloseNotificationCenter);
        }
        self.dispatch(msgs);
        // Minimise first so eframe's `ViewportInfo::visible()` becomes `false` and skips `App::ui`
        // and GL rendering, then hide so the window leaves the taskbar.
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
    }

    /// Drains commands from the Windows notification-area icon and dispatches them.
    /// Clears the hidden-to-tray flag once the window is really back. Tray "Open" and a second
    /// launch clear it through `rt.activate`; this covers a restore from elsewhere. `ui` can run
    /// in the same pass in which `logic` hid the window (the minimise lands later), so only a
    /// change from minimised to not minimised counts.
    fn note_reshown(&mut self, ctx: &egui::Context) {
        if !self.hidden_to_tray.load(Ordering::Acquire) {
            self.seen_minimized = false;
            return;
        }
        match ctx.input(|i| i.viewport().minimized) {
            Some(true) => self.seen_minimized = true,
            Some(false) if self.seen_minimized => {
                self.hidden_to_tray.store(false, Ordering::Release);
                self.seen_minimized = false;
            }
            _ => {}
        }
    }

    fn drain_tray(&mut self, ctx: &egui::Context) {
        let cmds: Vec<_> = match &self.tray {
            Some(tray) => tray.commands().try_iter().collect(),
            None => return,
        };
        let mut msgs = Vec::new();
        let mut quit = false;
        for cmd in cmds {
            match tray::dispatch_command(&self.state, cmd) {
                TrayOutcome::AppMsg(msg) => msgs.push(*msg),
                TrayOutcome::Quit => quit = true,
            }
        }
        if !msgs.is_empty() {
            self.dispatch(msgs);
        }
        if quit {
            self.request_quit(ctx);
        }
    }
}

/// The message for a clicked toast: the update toast opens the update dialog, any other
/// carries the camera it was about.
/// What a toast click does. The launch string names the update toast, an action (the startup
/// summary opens the notification centre) or else the camera an event toast is about.
fn toast_activation(launch: String) -> Msg {
    use crate::actions::{ActionId, from_toast_launch};
    if launch == crate::update::UPDATE_TOAST_LAUNCH {
        return Msg::OpenUpdate;
    }
    match from_toast_launch(&launch) {
        // Open rather than toggle: the click must never close a centre that is already open.
        Some(ActionId::Notifications) => Msg::OpenNotificationCenter,
        _ => Msg::ToastActivated(DeviceId::new(launch)),
    }
}

impl CamDeckApp {
    /// Eco gives cold pages back to Windows after startup and while the window is away.
    fn trim_when_due(&mut self, window: eco::Window) {
        let eco = self.state.settings.eco;
        if self
            .trimmer
            .due(std::time::Instant::now(), eco, window.away())
        {
            // The call can take tens of milliseconds on a large working set: not on the UI thread.
            let spawned = std::thread::Builder::new()
                .name("eco-trim".into())
                .spawn(|| {
                    let ok = eco::trim_working_set();
                    tracing::debug!(ok, "eco trimmed the working set");
                });
            if let Err(e) = spawned {
                tracing::debug!("eco trim thread did not start: {e}");
            }
        }
    }
}

impl eframe::App for CamDeckApp {
    /// Runs before every frame and, unlike [`Self::ui`], also while the window is hidden (for
    /// example minimised) once a repaint is requested. The scheduler ticker requests one every
    /// 5 s, so scheduled presets keep firing with the window hidden.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.handle_close_request(ctx);
        self.drain_tray(ctx);
        self.note_reshown(ctx);
        ui::mcp_connect::sweep_revealed(ctx);
        if let Some(saved) = self.mcp_http_regenerated.take() {
            let (kind, key) = ui::mcp_connect::regenerate_toast(saved);
            ui::toast::notify(ctx, kind, i18n::t(key));
        }
        if std::mem::take(&mut self.state.mcp_migrated_off) {
            let key = i18n::Key::McpAccessMigratedOff;
            ui::toast::notify(ctx, ui::toast::ToastKind::Warning, i18n::t(key));
        }
        let hidden_to_tray = self.hidden_to_tray.load(Ordering::Acquire);
        if self.phase != Phase::Running {
            if hidden_to_tray {
                // Starting hidden in the tray: `ui` will not run until the user opens the window,
                // so advance startup here (tiles, bridges, update ticker, preset scheduler).
                self.startup();
                if self.phase != Phase::Running {
                    ctx.request_repaint();
                }
            }
            return;
        }
        let mut window = eco::Window::read(ctx);
        if hidden_to_tray {
            window.hidden = true;
            window.unfocused = true;
        }
        // First, so a fetch Eco held back goes out when the window is back (ADR-0037).
        self.dispatch(vec![Msg::WindowAway(window.away())]);
        self.serve_agents();
        let incoming = self.incoming();
        self.dispatch(incoming);
        // With the window hidden `ui` does not run, so streams and the detector feed are
        // managed here (Eco pauses non-detection streams; non-Eco keeps streams live and
        // still feeds local detection).
        let msgs = if self.state.settings.eco {
            ui::grid::background(&self.state, &self.rt.tiles, &mut self.ui.grid, window)
        } else if window.hidden {
            ui::grid::background_detect(&self.state, &self.rt.tiles, &mut self.ui.grid)
        } else {
            Vec::new()
        };
        self.dispatch(msgs);
        self.trim_when_due(window);
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.note_reshown(ui.ctx());
        let first = self.phase != Phase::Running;
        if !first {
            self.serve_agents();
        }
        let incoming = self.incoming();
        self.dispatch(incoming);
        let dialogs = DialogContext {
            data_dir: self.rt.data_dir(),
            store: &self.rt.store,
            discovery: self.discovery.as_ref(),
            runtime_handle: &self.rt.handle,
            bridges_root: &self.rt.bridges_root,
            bridge_states: &self.bridge_states,
            login_steps: &self.rt.login_steps,
        };
        let msgs = ui::draw(
            ui,
            frame,
            &self.state,
            &self.rt.tiles,
            &dialogs,
            &mut self.ui,
        );
        self.dispatch(msgs);
        self.resolve_mcp_prompt();
        self.expire_mcp_prompts();
        if first {
            // The skeleton is painted first; then tiles, then bridges on the next frame.
            self.startup();
            ui.ctx().request_repaint();
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // Remove the tray icon first so it never lingers while streams/bridges shut down.
        self.tray.take();
        self.ui.grid.detect.shutdown();
        self.rt.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use camdeck_config::model::Config;
    use camdeck_config::store::ConfigStore;
    use camdeck_core::secret::{InMemorySecretStore, SecretStore};
    use camdeck_lan::provider::LanProvider;

    use super::*;
    use crate::state::Dialog;

    const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/studio");

    #[test]
    fn the_update_toast_opens_the_update_dialog() {
        assert!(matches!(
            toast_activation(crate::update::UPDATE_TOAST_LAUNCH.to_string()),
            Msg::OpenUpdate
        ));
        assert!(matches!(
            toast_activation("cam-1".to_string()),
            Msg::ToastActivated(d) if d == DeviceId::new("cam-1")
        ));
    }

    #[test]
    fn the_startup_summary_toast_opens_the_notification_centre() {
        use crate::actions::{ActionId, toast_launch};
        assert!(matches!(
            toast_activation(toast_launch(ActionId::Notifications)),
            Msg::OpenNotificationCenter
        ));
        // Per-event toasts still focus their camera, even one whose id looks like an action id.
        for cam in ["cam-1", "view.notifications"] {
            assert!(matches!(
                toast_activation(cam.to_string()),
                Msg::ToastActivated(d) if d == DeviceId::new(cam)
            ));
        }
    }

    fn runtime(tokio: &tokio::runtime::Runtime, home: &Path) -> Runtime {
        let dir = DataDir::resolve(Some(home.join("data").into()), Path::new("E:\\unused"));
        let store: Arc<dyn SecretStore> = Arc::new(InMemorySecretStore::new());
        let lan = Arc::new(LanProvider::new(store.clone(), None));
        Runtime::new(
            tokio.handle().clone(),
            Arc::new(ConfigStore::new(dir)),
            store,
            lan,
            home.join("bridges"),
        )
    }

    fn tokio_rt() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("runtime")
    }

    /// A fake Studio folder from the synthetic fixtures, inside `base`.
    fn fake_studio(base: &Path) -> PathBuf {
        let root = base.join("Ezviz Studio");
        let config = root.join("config");
        std::fs::create_dir_all(&config).unwrap();
        let fixtures = Path::new(FIXTURES);
        for file in [
            "AppConfig.ini",
            "DevInfoConfig.ini",
            "PlayScene_fakeuser.ini",
        ] {
            std::fs::copy(fixtures.join(file), config.join(file)).unwrap();
        }
        std::fs::copy(fixtures.join("UserConfig.xml"), root.join("UserConfig.xml")).unwrap();
        root
    }

    fn app(tokio: &tokio::runtime::Runtime, home: &Path) -> CamDeckApp {
        let rt = runtime(tokio, home);
        let state = AppState::new(rt.config.data_dir(), &Config::default(), Default::default());
        CamDeckApp::new(state, rt, None, None, None, home.to_path_buf())
    }

    struct RefusingStore(InMemorySecretStore);

    impl SecretStore for RefusingStore {
        fn get(
            &self,
            r: &camdeck_core::ids::CredentialRef,
        ) -> Result<secrecy::SecretString, camdeck_core::secret::SecretError> {
            self.0.get(r)
        }

        fn set(
            &self,
            _: &camdeck_core::ids::CredentialRef,
            _: &secrecy::SecretString,
        ) -> Result<(), camdeck_core::secret::SecretError> {
            Err(camdeck_core::secret::SecretError::Unavailable(
                "refused".to_owned(),
            ))
        }

        fn delete(
            &self,
            r: &camdeck_core::ids::CredentialRef,
        ) -> Result<(), camdeck_core::secret::SecretError> {
            self.0.delete(r)
        }
    }

    fn app_with_store(
        tokio: &tokio::runtime::Runtime,
        home: &Path,
        store: Arc<dyn SecretStore>,
    ) -> CamDeckApp {
        let dir = DataDir::resolve(Some(home.join("data").into()), Path::new("E:\\unused"));
        let lan = Arc::new(LanProvider::new(store.clone(), None));
        let rt = Runtime::new(
            tokio.handle().clone(),
            Arc::new(ConfigStore::new(dir)),
            store,
            lan,
            home.join("bridges"),
        );
        let state = AppState::new(rt.config.data_dir(), &Config::default(), Default::default());
        let mut app = CamDeckApp::new(state, rt, None, None, None, home.to_path_buf());
        app.start_mcp();
        app
    }

    #[test]
    fn a_saved_token_replacement_is_reported_as_saved() {
        let tokio = tokio_rt();
        let home = tempfile::tempdir().unwrap();
        let mut app = app_with_store(&tokio, home.path(), Arc::new(InMemorySecretStore::new()));
        assert_eq!(app.mcp_http_regenerated, None);
        app.state.mcp_http_epoch += 1;
        app.sync_mcp_gates();
        assert_eq!(app.mcp_http_regenerated, Some(true));
        assert_eq!(app.mcp_http.generation(), 1);
    }

    #[test]
    fn a_refused_token_replacement_is_reported_and_the_server_stays_off() {
        let tokio = tokio_rt();
        let home = tempfile::tempdir().unwrap();
        let store = Arc::new(RefusingStore(InMemorySecretStore::new()));
        let mut app = app_with_store(&tokio, home.path(), store);
        app.state.settings.mcp_allow = true;
        app.state.settings.mcp_http_port = 49_321;
        app.state.mcp_http_epoch += 1;
        app.sync_mcp_gates();
        assert_eq!(app.mcp_http_regenerated, Some(false));
        assert_eq!(app.mcp_http.generation(), 0);
        assert_eq!(app.mcp_http.status(), crate::mcp_http::HttpStatus::NoToken);
    }

    fn agent_job(
        call: camdeck_mcp_proto::Call,
    ) -> (
        crate::mcp::Job,
        tokio::sync::oneshot::Receiver<
            Result<camdeck_mcp_proto::Reply, camdeck_mcp_proto::Failure>,
        >,
    ) {
        let (reply, answer) = tokio::sync::oneshot::channel();
        (
            crate::mcp::Job {
                call,
                client: "test".into(),
                session: 1,
                reply,
            },
            answer,
        )
    }

    #[test]
    fn control_confirmation_can_be_allowed_once_for_one_connection_session() {
        use crate::ui::mcp_confirmation::Choice;
        use camdeck_config::model::McpConfirmation;
        use camdeck_mcp_proto::Call;

        let tokio = tokio_rt();
        let home = tempfile::tempdir().unwrap();
        let mut app = app(&tokio, home.path());
        app.state.settings.mcp_allow = true;
        app.state.settings.mcp_control = true;
        app.state.settings.mcp_confirmation = McpConfirmation::Control;
        app.sync_mcp_gates();

        let (first, first_answer) = agent_job(Call::SetEco { on: true });
        app.run_agent_jobs(vec![first], crate::mcp::handle);
        assert_eq!(app.ui.mcp_confirmation.prompts.len(), 1);
        assert_eq!(app.ui.mcp_confirmation.prompts[0].client, "test");
        app.ui.mcp_confirmation.choice = Some((1, Choice::Session));
        app.resolve_mcp_prompt();
        assert!(app.state.settings.eco);
        assert!(tokio.block_on(first_answer).unwrap().is_ok());

        let (second, second_answer) = agent_job(Call::SetEco { on: false });
        app.run_agent_jobs(vec![second], crate::mcp::handle);
        assert!(app.ui.mcp_confirmation.prompts.is_empty());
        assert!(!app.state.settings.eco);
        assert!(tokio.block_on(second_answer).unwrap().is_ok());

        let (other, _) = {
            let (reply, answer) = tokio::sync::oneshot::channel();
            (
                crate::mcp::Job {
                    call: Call::SetEco { on: true },
                    client: "other".into(),
                    session: 2,
                    reply,
                },
                answer,
            )
        };
        app.run_agent_jobs(vec![other], crate::mcp::handle);
        assert_eq!(app.ui.mcp_confirmation.prompts.len(), 1);
    }

    #[test]
    fn confirmation_expiry_returns_an_explicit_timeout_failure() {
        use camdeck_mcp_proto::{Call, ErrorCode};
        let tokio = tokio_rt();
        let home = tempfile::tempdir().unwrap();
        let mut app = app(&tokio, home.path());
        app.state.settings.mcp_allow = true;
        app.state.settings.mcp_control = true;
        app.state.settings.mcp_confirmation = camdeck_config::model::McpConfirmation::Control;
        app.sync_mcp_gates();
        let (job, answer) = agent_job(Call::SetEco { on: true });
        app.run_agent_jobs(vec![job], crate::mcp::handle);
        let pending = app.mcp_pending.get_mut(&1).unwrap();
        pending.deadline = Instant::now() - Duration::from_millis(1);
        app.expire_mcp_prompts();
        let failure = tokio.block_on(answer).unwrap().unwrap_err();
        assert_eq!(failure.code, ErrorCode::Timeout);
        assert!(failure.message.contains("waiting for confirmation"));
        assert!(app.ui.mcp_confirmation.prompts.is_empty());
    }

    #[test]
    fn a_panicked_app_refuses_before_creating_a_confirmation_prompt() {
        use camdeck_mcp_proto::{Call, ErrorCode};
        let tokio = tokio_rt();
        let home = tempfile::tempdir().unwrap();
        let mut app = app(&tokio, home.path());
        app.state.settings.mcp_allow = true;
        app.state.settings.mcp_control = true;
        app.state.settings.mcp_confirmation = camdeck_config::model::McpConfirmation::All;
        app.mcp_broken = true;
        let (job, answer) = agent_job(Call::AppStatus);
        app.run_agent_jobs(vec![job], crate::mcp::handle);
        let failure = tokio.block_on(answer).unwrap().unwrap_err();
        assert_eq!(failure.code, ErrorCode::Internal);
        assert!(app.ui.mcp_confirmation.prompts.is_empty());
    }

    fn port_is_free(port: u16) -> bool {
        (0..100).any(|_| {
            let free = std::net::TcpListener::bind(("127.0.0.1", port)).is_ok();
            if !free {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            free
        })
    }

    #[test]
    fn a_panic_after_a_partial_change_stops_agent_access_until_restart() {
        use crate::mcp_http::HttpStatus;
        use camdeck_mcp_proto::{Call, ErrorCode};
        let tokio = tokio_rt();
        let home = tempfile::tempdir().unwrap();
        let mut app = app_with_store(&tokio, home.path(), Arc::new(InMemorySecretStore::new()));
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        app.state.settings.mcp_allow = true;
        app.state.settings.mcp_http_port = port;
        app.sync_mcp_gates();
        assert_eq!(app.state.mcp_http_status, HttpStatus::Running);

        let (first, first_answer) = agent_job(Call::AppStatus);
        let eco = app.state.settings.eco;
        app.run_agent_jobs(vec![first], |app, _job| {
            app.state.settings.eco = !eco;
            panic!("a bug half way through a tool handler");
        });
        let failure = tokio.block_on(first_answer).unwrap().unwrap_err();
        assert_eq!(failure.code, ErrorCode::Internal);

        let mut ran = 0;
        let (second, second_answer) = agent_job(Call::AppStatus);
        app.run_agent_jobs(vec![second], |_, job| {
            ran += 1;
            let _ = job.reply.send(Err(camdeck_mcp_proto::Failure::new(
                ErrorCode::Internal,
                "ran",
            )));
        });
        assert_eq!(ran, 0, "no call runs on state a panic may have broken");
        let refused = tokio.block_on(second_answer).unwrap().unwrap_err();
        assert_eq!(refused.code, ErrorCode::Internal);
        assert_eq!(refused.message, failure.message);

        assert_eq!(app.state.mcp_http_status, HttpStatus::Broken);
        assert!(port_is_free(port), "the listener is down");
        // Neither the next frame nor turning access off and on brings it back.
        app.state.settings.mcp_allow = false;
        app.sync_mcp_gates();
        app.state.settings.mcp_allow = true;
        app.sync_mcp_gates();
        assert_eq!(app.state.mcp_http_status, HttpStatus::Broken);
        assert_eq!(app.mcp_http.status(), HttpStatus::Off);
        assert!(port_is_free(port));
    }

    #[test]
    fn the_shared_eco_flag_follows_the_setting_live() {
        use std::sync::atomic::Ordering;
        let tokio = tokio_rt();
        let home = tempfile::tempdir().unwrap();
        let mut app = app(&tokio, home.path());
        assert!(!app.rt.eco.load(Ordering::Relaxed));
        app.dispatch(vec![Msg::SetEco(true)]);
        assert!(app.rt.eco.load(Ordering::Relaxed));
        app.dispatch(vec![Msg::SetEco(false)]);
        assert!(!app.rt.eco.load(Ordering::Relaxed));
    }

    #[test]
    fn dialog_context_exposes_runtime_services() {
        let tokio = tokio_rt();
        let home = tempfile::tempdir().unwrap();
        let app = app(&tokio, home.path());
        let dialogs = app.dialog_context();
        assert_eq!(dialogs.data_dir.root(), app.rt.data_dir().root());
        assert_eq!(dialogs.bridges_root, app.rt.bridges_root.as_path());
        assert!(dialogs.discovery.is_none());
        assert_eq!((dialogs.bridge_states)("ezviz"), None);
        assert!(Arc::ptr_eq(dialogs.store, &app.rt.store));
        assert!(Arc::ptr_eq(dialogs.login_steps, &app.rt.login_steps));
    }

    #[test]
    fn first_start_opens_import_when_studio_found() {
        let tokio = tokio_rt();
        let home = tempfile::tempdir().unwrap();
        let studio = fake_studio(home.path());
        let mut app = app(&tokio, home.path());
        app.offer_import(&[home.path().join("missing"), studio]);
        assert_eq!(app.state.dialogs.open, Some(Dialog::Import));
    }

    #[test]
    fn no_studio_means_no_import_dialog() {
        let tokio = tokio_rt();
        let home = tempfile::tempdir().unwrap();
        let mut app = app(&tokio, home.path());
        app.offer_import(&[home.path().join("missing")]);
        assert_eq!(app.state.dialogs.open, None);
    }

    #[test]
    fn single_instance_signal_wakes_and_shows_window_from_tray() {
        use std::sync::mpsc;
        use std::time::Duration;

        let tokio = tokio_rt();
        let home = tempfile::tempdir().unwrap();
        let hash = uuid::Uuid::new_v4().simple().to_string()[..16].to_owned();
        let guard = match crate::single_instance::acquire(&hash) {
            crate::single_instance::Instance::Primary(g) => g,
            crate::single_instance::Instance::Secondary => panic!("expected primary"),
        };
        let (wake_tx, wake_rx) = mpsc::channel();
        guard.set_wake(Box::new(move || {
            let _ = wake_tx.send(());
        }));

        let hidden = Arc::new(AtomicBool::new(true));
        let explicit_quit = Arc::new(AtomicBool::new(false));
        let activated = Arc::new(AtomicBool::new(false));
        let mut rt = runtime(&tokio, home.path());
        let act_flag = Arc::clone(&activated);
        let hidden_flag = Arc::clone(&hidden);
        rt.activate = Some(Box::new(move || {
            hidden_flag.store(false, Ordering::Release);
            act_flag.store(true, Ordering::Release);
        }));
        let state = AppState::new(rt.config.data_dir(), &Config::default(), Default::default());
        let mut app = CamDeckApp::new(
            state,
            rt,
            None,
            None,
            Some(guard),
            home.path().to_path_buf(),
        );
        app.set_tray_flags(Arc::clone(&hidden), explicit_quit);

        assert!(crate::single_instance::signal_existing(&hash));
        wake_rx
            .recv_timeout(Duration::from_secs(1))
            .expect("single-instance wake callback fires");

        let msgs = app.incoming();
        assert!(msgs.iter().any(|m| matches!(m, Msg::ShellActivate)));
        app.dispatch(msgs);
        assert!(
            activated.load(Ordering::Acquire),
            "window activate hook ran"
        );
        assert!(
            !hidden.load(Ordering::Acquire),
            "hidden-to-tray flag cleared when window is shown"
        );
    }

    /// Regression: `ui` ran in the pass where `logic` hid the window and cleared the flag, so
    /// the hidden app kept the foreground repaint rate and skipped background detection.
    #[test]
    fn hiding_in_logic_survives_the_ui_of_the_same_pass_until_a_real_restore() {
        let tokio = tokio_rt();
        let home = tempfile::tempdir().unwrap();
        let mut app = app(&tokio, home.path());
        app.state.settings.close_to_tray = true;
        app.tray_available = true;
        let ctx = egui::Context::default();
        let pass = |app: &mut CamDeckApp, close: bool, minimized: bool| {
            let mut raw = egui::RawInput::default();
            raw.viewports.insert(
                egui::ViewportId::ROOT,
                egui::ViewportInfo {
                    events: if close {
                        vec![egui::ViewportEvent::Close]
                    } else {
                        Vec::new()
                    },
                    minimized: Some(minimized),
                    ..Default::default()
                },
            );
            let _ = ctx.run_logic(&raw, |ctx| {
                app.handle_close_request(ctx); // what `logic` does
                app.note_reshown(ctx); // what `ui` does in the same pass
            });
            app.hidden_to_tray.load(Ordering::Acquire)
        };
        assert!(
            pass(&mut app, true, false),
            "the hide survives its own pass"
        );
        assert!(
            pass(&mut app, false, false),
            "the minimise has not landed yet"
        );
        assert!(pass(&mut app, false, true), "minimised and hidden");
        assert!(!pass(&mut app, false, false), "restored: the flag clears");
    }

    #[test]
    fn close_request_cancels_and_hides_to_tray_unless_disabled_or_explicit_quit() {
        let tokio = tokio_rt();
        let home = tempfile::tempdir().unwrap();
        let mut app = app(&tokio, home.path());

        let run_close = |app: &mut CamDeckApp| -> Vec<egui::ViewportCommand> {
            let ctx = egui::Context::default();
            let mut raw = egui::RawInput::default();
            raw.viewports.insert(
                egui::ViewportId::ROOT,
                egui::ViewportInfo {
                    events: vec![egui::ViewportEvent::Close],
                    ..Default::default()
                },
            );
            let out = ctx.run_logic(&raw, |ctx| app.handle_close_request(ctx));
            out.viewport_commands
                .get(&egui::ViewportId::ROOT)
                .cloned()
                .unwrap_or_default()
        };

        // Default (close_to_tray = false): close proceeds without CancelClose.
        let cmds = run_close(&mut app);
        assert!(!cmds.contains(&egui::ViewportCommand::CancelClose));
        assert!(!app.hidden_to_tray.load(Ordering::Acquire));

        // close_to_tray = true but no tray icon: the window closes instead of vanishing.
        app.state.settings.close_to_tray = true;
        let cmds = run_close(&mut app);
        assert!(!cmds.contains(&egui::ViewportCommand::CancelClose));
        assert!(!app.hidden_to_tray.load(Ordering::Acquire));
        app.tray_available = true;

        // close_to_tray = true: close is cancelled, open popups close, and the window hides.
        app.state.settings.close_to_tray = true;
        app.state.dialogs.open = Some(Dialog::Settings);
        app.state.notifications.open = true;
        let cmds = run_close(&mut app);
        assert!(cmds.contains(&egui::ViewportCommand::CancelClose));
        assert!(cmds.contains(&egui::ViewportCommand::Minimized(true)));
        assert!(cmds.contains(&egui::ViewportCommand::Visible(false)));
        assert!(app.hidden_to_tray.load(Ordering::Acquire));
        assert_eq!(app.state.dialogs.open, None);
        assert!(!app.state.notifications.open);

        // Explicit quit bypasses close_to_tray and lets the app exit.
        app.explicit_quit.store(true, Ordering::Release);
        let cmds = run_close(&mut app);
        assert!(!cmds.contains(&egui::ViewportCommand::CancelClose));
    }
}
