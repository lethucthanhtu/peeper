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

use eframe::egui;

use camdeck_config::paths::DataDir;
use camdeck_core::ids::DeviceId;
use camdeck_core::traits::Discovery;

use crate::eco;
use crate::single_instance::{Guard, ShellEvent};
use crate::state::{AppState, Msg, update};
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
        }
        .with_mcp_gates()
    }

    fn with_mcp_gates(self) -> Self {
        self.sync_mcp_gates();
        self
    }

    /// Mirrors the two switches to the AI agent link, which opens or closes its pipe to match.
    fn sync_mcp_gates(&self) {
        self.mcp.shared.set_gates(
            self.state.settings.mcp_allow,
            self.state.settings.mcp_control,
        );
        self.mcp.sync();
    }

    /// Tells the AI agent link where its pipe lives. The pipe itself exists only while
    /// "Allow AI agents" is on. Call once, after the window's repaint hook is set.
    pub fn start_mcp(&self) {
        let pipe = crate::mcp::pipe_name(self.rt.config.data_dir());
        self.mcp
            .configure(&self.rt.handle, pipe, self.rt.repaint.clone());
    }

    /// Runs the tool calls AI agents sent since the last frame.
    fn serve_agents(&mut self) {
        for job in self.mcp.take_jobs() {
            crate::mcp::handle(self, job);
        }
        self.state.mcp_agents = self.mcp.shared.agents();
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
        match crate::autostart::repair(&*self.rt.run_key, &self.rt.exe_path) {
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
        self.rt.eco.store(
            self.state.settings.eco,
            std::sync::atomic::Ordering::Relaxed,
        );
        self.sync_mcp_gates();
    }
}

/// The message for a clicked toast: the update toast opens the update dialog, any other
/// carries the camera it was about.
fn toast_activation(launch: String) -> Msg {
    if launch == crate::update::UPDATE_TOAST_LAUNCH {
        Msg::OpenUpdate
    } else {
        Msg::ToastActivated(DeviceId::new(launch))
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
        if self.phase == Phase::Running {
            let window = eco::Window::read(ctx);
            // First, so a fetch Eco held back goes out when the window is back (ADR-0037).
            self.dispatch(vec![Msg::WindowAway(window.away())]);
            self.serve_agents();
            let incoming = self.incoming();
            self.dispatch(incoming);
            // Eco with the window hidden: `ui` does not run, so the streams and the detector
            // feed are managed here.
            let msgs = ui::grid::background(&self.state, &self.rt.tiles, &mut self.ui.grid, window);
            self.dispatch(msgs);
            self.trim_when_due(window);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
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
        if first {
            // The skeleton is painted first; then tiles, then bridges on the next frame.
            self.startup();
            ui.ctx().request_repaint();
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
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
}
