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

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use eframe::egui;

use camdeck_config::paths::DataDir;
use camdeck_core::traits::Discovery;

use crate::engine::{Engine, Phase};
use crate::mcp_confirm::McpGate;
use crate::single_instance::Guard;
use crate::state::{AppState, Msg};
use crate::tray::{self, CloseAction, CloseRequest, MenuLabels, TrayIcon};
use crate::ui::{self, DialogContext, UiState, bridges, import};
use crate::wiring::Runtime;
use crate::{eco, i18n};

/// `Msg::OpenImport` on first start: a Studio profile is found under `roots` and no import
/// was recorded in `dir` yet.
pub fn first_start_dialog(roots: &[PathBuf], dir: &DataDir) -> Option<Msg> {
    import::should_offer(roots, dir).map(|_| Msg::OpenImport)
}

#[cfg(test)]
mod background_tests;
mod mcp_agents;

pub struct CamDeckApp {
    // Before `engine`: fields drop in this order, and the UI writes what it learned to the data
    // folder when it drops, so the engine's single-instance guard must still be held.
    pub ui: UiState,
    discovery: Option<Arc<dyn Discovery>>,
    bridge_states: bridges::StateLookup,
    /// The window-free core (ADR-0089).
    engine: Engine,
    /// The AI agent link (ADR-0038): idle until [`Self::start_mcp`].
    pub(crate) mcp: crate::mcp::Mcp,
    /// The loopback HTTP server for AI apps (ADR-0047): idle until [`Self::start_mcp`].
    mcp_http: crate::mcp_http::HttpHost,
    /// How many token regenerations were already carried out.
    mcp_http_epoch_seen: u64,
    /// How the last token replacement ended, until the next frame shows its toast.
    mcp_http_regenerated: Option<bool>,
    /// A tool call panicked: agents are refused and the HTTP server stays off until restart.
    /// Agent calls: the switches, the confirmation prompt and the panic latch (ADR-0062).
    mcp_gate: McpGate,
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

/// Lets the MCP handler and `main` keep using `app.state` and `app.rt` (ADR-0089).
/// Engine steps that dispatch skip `CamDeckApp::sync_shell`: call it after them.
impl std::ops::Deref for CamDeckApp {
    type Target = Engine;

    fn deref(&self) -> &Engine {
        &self.engine
    }
}

impl std::ops::DerefMut for CamDeckApp {
    fn deref_mut(&mut self) -> &mut Engine {
        &mut self.engine
    }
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
        CamDeckApp {
            ui: UiState::default(),
            discovery,
            bridge_states,
            engine: Engine::new(state, rt, tokio, shell, exe_dir),
            mcp: crate::mcp::Mcp::default(),
            mcp_http: crate::mcp_http::HttpHost::default(),
            mcp_http_epoch_seen: 0,
            mcp_http_regenerated: None,
            mcp_gate: McpGate::default(),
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
            tray.set_labels(MenuLabels::for_state(&self.state));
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
            self.mcp_gate.reset_sessions();
        }
        self.mcp_gate.observe(self.mcp_policy());
        let settings = &self.state.settings;
        let want = (!self.mcp_gate.broken() && settings.mcp_allow && settings.mcp_http_port != 0)
            .then_some(settings.mcp_http_port);
        self.mcp_http.sync(want);
        self.state.mcp_http_status = if self.mcp_gate.broken() {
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

    /// Advances startup. Only its last step dispatches, so the mirrors are synced after it.
    fn startup(&mut self) {
        self.engine.startup();
        if self.phase == Phase::Running {
            self.sync_shell();
        }
    }

    pub(crate) fn dispatch(&mut self, msgs: Vec<Msg>) {
        self.engine.dispatch(msgs);
        self.sync_shell();
    }

    /// Mirrors the state to what the shell owns: the AI agent switches and the tray menu.
    fn sync_shell(&mut self) {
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
        if self.state.dialogs.open.is_some() || self.state.notifications.open {
            self.ui.popups.suppress_handoff();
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
        let hidden = self.hidden_to_tray.load(Ordering::Acquire);
        let mut msgs = Vec::new();
        let mut quit = false;
        for cmd in cmds {
            let plan = tray::plan_command(&self.state, cmd, hidden);
            msgs.extend(plan.msgs);
            quit |= plan.quit;
        }
        if !msgs.is_empty() {
            self.dispatch(msgs);
        }
        if quit {
            self.request_quit(ctx);
        }
    }
}

impl eframe::App for CamDeckApp {
    /// Runs before every frame and, unlike [`Self::ui`], also while the window is hidden (for
    /// example minimised) once a repaint is requested. The scheduler ticker requests one every
    /// 5 s, so scheduled presets keep firing with the window hidden.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        ui::story_tick::advance_story(
            &self.engine.state,
            &mut self.ui.grid.detect,
            ctx,
            std::time::Instant::now(),
        );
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
        self.engine.window_changed(window);
        self.sync_shell();
        self.serve_agents();
        if !self.ui.mcp_confirmation.prompts.is_empty() {
            // A waiting prompt times out without a click, even with the window hidden.
            ctx.request_repaint_after(std::time::Duration::from_secs(1));
        }
        let incoming = self.incoming();
        self.dispatch(incoming);
        // With the window hidden `ui` does not run, so streams and the detector feed are
        // managed here (Eco pauses non-detection streams; non-Eco keeps streams live and
        // still feeds local detection).
        let msgs = if self.state.settings.eco {
            ui::grid::background(
                &self.engine.state,
                &self.engine.rt.tiles,
                &mut self.ui.grid,
                window,
                ctx,
            )
        } else if window.hidden {
            ui::grid::background_detect(
                &self.engine.state,
                &self.engine.rt.tiles,
                &mut self.ui.grid,
                ctx,
            )
        } else {
            Vec::new()
        };
        self.dispatch(msgs);
        self.engine.trim_when_due(window);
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
            data_dir: self.engine.rt.data_dir(),
            store: &self.engine.rt.store,
            discovery: self.discovery.as_ref(),
            runtime_handle: &self.engine.rt.handle,
            bridges_root: &self.engine.rt.bridges_root,
            bridge_states: &self.bridge_states,
            login_steps: &self.engine.rt.login_steps,
        };
        let msgs = ui::draw(
            ui,
            frame,
            &self.engine.state,
            &self.engine.rt.tiles,
            &dialogs,
            &mut self.ui,
        );
        self.dispatch(msgs);
        self.resolve_mcp_prompt();
        if first {
            // The skeleton is painted first; then tiles, then bridges on the next frame.
            self.startup();
            ui.ctx().request_repaint();
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // A copied MCP token must not outlive the app: its timer thread dies with the process.
        crate::mcp_clipboard::clear_now_if_unchanged();
        // Remove the tray icon first so it never lingers while streams/bridges shut down.
        self.tray.take();
        // Settings can change and the user can quit before the next logic pass. Run the same
        // story sync once more so disabling tracking wipes learned.json before Hub is dropped.
        ui::story_tick::advance_story(
            &self.engine.state,
            &mut self.ui.grid.detect,
            &egui::Context::default(),
            std::time::Instant::now(),
        );
        self.dispatch(vec![Msg::Scan(crate::state::scan::ScanEvent::Shutdown)]);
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
    use crate::engine::tests::runtime;
    pub(super) use crate::engine::tests::tokio_rt;
    use crate::state::Dialog;

    const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/studio");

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

    pub(super) fn app(tokio: &tokio::runtime::Runtime, home: &Path) -> CamDeckApp {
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
                remember: true,
                reply,
            },
            answer,
        )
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

    /// Reports, when dropped, whether the guard is still held and the app runtime still exists.
    struct DropProbe {
        name: &'static str,
        hash: String,
        rt_alive: std::sync::Weak<()>,
        seen: std::sync::mpsc::Sender<(&'static str, bool, bool)>,
    }

    impl Drop for DropProbe {
        fn drop(&mut self) {
            let guard_held = matches!(
                crate::single_instance::acquire(&self.hash),
                crate::single_instance::Instance::Secondary
            );
            let rt_alive = self.rt_alive.upgrade().is_some();
            let _ = self.seen.send((self.name, guard_held, rt_alive));
        }
    }

    impl crate::gamepad::PadSource for DropProbe {
        fn poll(&mut self) -> Vec<crate::gamepad::PadEvent> {
            Vec::new()
        }
    }

    /// The UI and background tasks can still write to the data folder while they drop, so the
    /// guard goes last: a second start must not count as a first start before that is over.
    #[test]
    fn the_guard_outlives_the_ui_and_the_tokio_runtime() {
        let tokio = tokio_rt();
        let home = tempfile::tempdir().unwrap();
        let hash = uuid::Uuid::new_v4().simple().to_string()[..16].to_owned();
        let guard = match crate::single_instance::acquire(&hash) {
            crate::single_instance::Instance::Primary(g) => g,
            crate::single_instance::Instance::Secondary => panic!("expected primary"),
        };
        let mut rt = runtime(&tokio, home.path());
        let alive = Arc::new(());
        let (seen, drops) = std::sync::mpsc::channel();
        let probe = |name| DropProbe {
            name,
            hash: hash.clone(),
            rt_alive: Arc::downgrade(&alive),
            seen: seen.clone(),
        };
        // A task that never ends is dropped by the Tokio runtime's own drop.
        let in_task = probe("tokio");
        tokio.spawn(async move {
            let _probe = in_task;
            std::future::pending::<()>().await;
        });
        let in_ui = probe("ui");
        rt.activate = Some(Box::new(move || {
            let _ = &alive;
        }));
        let state = AppState::new(rt.config.data_dir(), &Config::default(), Default::default());
        let mut app = CamDeckApp::new(
            state,
            rt,
            None,
            Some(tokio),
            Some(guard),
            home.path().to_path_buf(),
        );
        app.ui.pad.attach(Box::new(in_ui));

        drop(app);

        let mut drops: Vec<_> = drops.try_iter().collect();
        drops.sort_unstable();
        // (what dropped, the guard was still held, the app runtime still existed)
        assert_eq!(drops, [("tokio", true, false), ("ui", true, true)]);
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
