//! CamDeck entry point: data dir, single instance, logging, config, then the window.
#![deny(unsafe_code)]
#![windows_subsystem = "windows"]

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::Context as _;
use camdeck_app::app::CamDeckApp;
use camdeck_app::single_instance::{self, Instance};
use camdeck_app::state::AppState;
use camdeck_app::ui::import;
use camdeck_app::wiring::Runtime;
use camdeck_app::{i18n, logging, notify_toast, paths, perf, update};
use camdeck_config::keyring_store::KeyringSecretStore;
use camdeck_config::store::ConfigStore;
use camdeck_core::secret::SecretStore;
use camdeck_core::traits::Discovery;
use camdeck_lan::discovery::{Targets, WsDiscovery};
use camdeck_lan::provider::LanProvider;
use clap::Parser;
use eframe::egui;

#[derive(Parser, Debug)]
#[command(name = "peeper", version, about = "Peeper camera viewer")]
struct Args {
    /// Run for 60 s, write a JSON perf report to this file, then exit.
    #[arg(long, value_name = "FILE")]
    perf_report: Option<PathBuf>,
    /// Print the ONVIF talk backchannel a LAN camera (id or name) offers, then exit. The
    /// window build has no console: pipe the output, e.g. `camdeck --probe-talk Gate | more`.
    #[arg(long, value_name = "DEVICE")]
    probe_talk: Option<String>,
    /// Start hidden in the Windows notification area (system tray) without showing the window.
    #[arg(long, alias = "background")]
    minimized: bool,
}

fn main() -> ExitCode {
    // The update helper (ADR-0039): a copy of this exe that installs an update and starts
    // Peeper again. It runs before anything else and never opens a window.
    let raw: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    if raw
        .first()
        .is_some_and(|a| a == update::helper::APPLY_UPDATE_ARG)
    {
        return match update::helper::Plan::parse(&raw) {
            Some(plan) => {
                let key = update::release_key::pinned().ok();
                update::helper::run(&plan, &update::WinHelperOs, key.as_ref());
                ExitCode::SUCCESS
            }
            None => ExitCode::from(2),
        };
    }
    let args = Args::parse();
    // Follow Windows UI language for pre-config error boxes.
    i18n::sync_lang(camdeck_config::model::LanguagePref::System);

    // 1. Data directory.
    let dir = match paths::data_dir() {
        Ok(d) => d,
        Err(paths::StartupError::DataDir { path, .. }) => {
            paths::show_data_dir_error(&path);
            return ExitCode::from(2);
        }
    };

    if let Some(device) = args.probe_talk {
        return probe_talk(&dir, &device);
    }

    // 2. Single instance.
    let hash16 = dir.canonical_hash16();
    let shell = match single_instance::acquire(&hash16) {
        Instance::Primary(g) => g,
        Instance::Secondary => {
            if camdeck_app::tray::secondary_should_activate(args.minimized) {
                single_instance::signal_existing(&hash16);
            }
            return ExitCode::SUCCESS;
        }
    };

    // 3. Logging (the level from config is read cheaply before the store is shared).
    let store = ConfigStore::new(dir.clone());
    // This must precede logging::init, which creates logs/ and ends first-install detection.
    let story_defaults_error = store.seed_fresh_install_defaults().err();
    let loaded = store.load_config();
    i18n::sync_lang(loaded.value.ui.language);
    let _log = logging::init(&dir, loaded.value.log_level.as_deref());
    if let Some(error) = story_defaults_error {
        tracing::warn!(
            error = %error,
            "could not enable tracking-story defaults for a fresh install; leaving them off"
        );
    }
    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        minimized = args.minimized,
        "Peeper starting"
    );
    match run(dir, store, loaded, shell, args.perf_report, args.minimized) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!(error = %e, "Peeper stopped with an error");
            single_instance::message_box_error(
                camdeck_app::brand::APP_NAME,
                &i18n::startup_failed(&e),
            );
            ExitCode::FAILURE
        }
    }
}

/// `--probe-talk`: one read-only DESCRIBE; prints formats and the verdict, never secrets.
fn probe_talk(dir: &camdeck_config::paths::DataDir, wanted: &str) -> ExitCode {
    let config = ConfigStore::new(dir.clone()).load_config().value;
    let Some(cam) = config
        .camera
        .iter()
        .filter(|c| c.provider.as_str() == "lan")
        .find(|c| c.id.as_str() == wanted || c.name.eq_ignore_ascii_case(wanted))
    else {
        println!("{wanted}: no LAN camera with this id or name");
        return ExitCode::FAILURE;
    };
    let secrets: Arc<dyn SecretStore> = Arc::new(KeyringSecretStore::new());
    let lan = LanProvider::new(secrets.clone(), None);
    lan.load(camdeck_app::wiring::lan_configs(std::slice::from_ref(cam)));
    let Some(device) = lan.device(&cam.id) else {
        println!("{wanted}: the camera config is invalid");
        return ExitCode::FAILURE;
    };
    let tokio = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(t) => t,
        Err(e) => {
            println!("starting the async runtime: {e}");
            return ExitCode::FAILURE;
        }
    };
    let result = tokio.block_on(camdeck_app::wiring::probe_device(device, secrets));
    print!("{}", camdeck_app::wiring::probe_report(&cam.name, &result));
    if result.is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn run(
    dir: camdeck_config::paths::DataDir,
    store: ConfigStore,
    loaded: camdeck_config::store::LoadOutcome<camdeck_config::model::Config>,
    shell: single_instance::Guard,
    perf_report: Option<PathBuf>,
    start_minimized: bool,
) -> anyhow::Result<()> {
    // 4. Config and layout.
    if loaded.read_only {
        tracing::warn!("config.toml is read-only for this session");
    }
    for w in &loaded.warnings {
        tracing::warn!(note = %w, "config.toml");
    }
    let layout = store.load_layout().value;
    let mut state = AppState::new(&dir, &loaded.value, layout);
    // Read when Peeper last ran before the heartbeat below overwrites it.
    state.notifications.seen_before = notify_toast::read_seen_marker(&dir.notify_seen());

    let tokio = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("camdeck-rt")
        .enable_all()
        .build()
        .context("starting the async runtime")?;
    let toast_cache = dir.toast_cache();
    tokio.spawn_blocking(move || notify_toast::prune_toast_cache_at_startup(&toast_cache));
    tokio.spawn(notify_toast::keep_seen_marker(
        dir.notify_seen(),
        std::time::Duration::from_secs(10),
    ));
    let seen_path = dir.notify_seen();
    let secrets: Arc<dyn SecretStore> = Arc::new(KeyringSecretStore::new());
    let discovery = Arc::new(WsDiscovery::new(Targets::Multicast));
    let lan = Arc::new(LanProvider::new(secrets.clone(), Some(discovery.clone())));
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("."));
    let mut rt = Runtime::new(
        tokio.handle().clone(),
        Arc::new(store),
        secrets.clone(),
        lan,
        exe_dir.join("bridges"),
    );

    rt.run_key = Arc::new(camdeck_app::autostart::RegistryRunKey::run());
    rt.http = Arc::new(camdeck_app::update::WinHttpClient::new());
    // Each data folder keeps its own sync account (ADR-0063); a folder whose profile id cannot be
    // read keeps sync off rather than falling back to a shared entry.
    let default_home = std::env::var_os("CAMDECK_HOME").is_none_or(|h| h.is_empty());
    let sync = camdeck_app::cloud::config::from_build().and_then(|cfg| {
        camdeck_app::cloud::profile::sync_secrets(secrets.clone(), dir.root(), default_home)
            .inspect_err(|e| tracing::warn!(kind = ?e.kind(), "sync profile unavailable"))
            .ok()
            .map(|s| (cfg, s))
    });
    if let Some((cfg, sync_secrets)) = sync {
        use camdeck_app::cloud::{directory, service, session};
        let base = cfg.base();
        let http = Arc::new(camdeck_app::cloud::WinHttpApi::new(cfg));
        let sessions = Arc::new(session::Sessions::new(http, sync_secrets.clone()));
        rt.sync = Arc::new(service::SupabaseSync::new(
            sessions.clone(),
            base,
            Box::new(service::ShellBrowser),
        ));
        let keys = Arc::new(
            camdeck_app::sync_keys::DirectoryKeys::new(
                Arc::new(directory::SupabaseDirectory::new(sessions.clone())),
                Arc::new(camdeck_app::sync_keys::SecretStoreKeys::new(sync_secrets)),
                camdeck_app::sync_keys::this_device_name(),
                camdeck_sync::recovery::KdfParams::DEFAULT,
            )
            .with_escrow(Arc::new(directory::SupabaseDirectory::new(
                sessions.clone(),
            ))),
        );
        rt.sync_keys = keys.clone();
        rt.records = Arc::new(
            camdeck_app::record_sync::runner::Records::new(
                Arc::new(camdeck_app::cloud::records::SupabaseRecords::new(sessions)),
                keys,
                camdeck_app::record_sync::state_file::StateFile::in_home(dir.root()),
            )
            .with_secrets(secrets.clone()),
        );
    }
    if let Ok(exe) = std::env::current_exe() {
        rt.exe_path = exe;
    }
    rt.metered = Arc::new(update::metered_connection);
    rt.msi = Arc::new(update::WinMsi);
    state.dev_build = update::install::is_dev_build(
        &rt.exe_path,
        env!("CARGO_PKG_VERSION"),
        rt.msi.registered_folder().as_deref(),
        &|p| p.is_file(),
    );
    if state.dev_build {
        tracing::info!("developer build: updates are offered as a download, never installed");
    }
    let helper_exe = rt.exe_path.clone();
    let updates = update::updates_dir(rt.data_dir().root());
    rt.start_helper = Arc::new(move |plan| update::spawn_helper(&helper_exe, &updates, plan));

    // 5. Window.
    let mut viewport = egui::ViewportBuilder::default().with_title(camdeck_app::brand::APP_NAME);
    if let Some(icon) = camdeck_app::brand::window_icon() {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Glow,
        viewport: viewport
            .with_decorations(state.settings.system_title_bar)
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([640.0, 400.0]),
        ..Default::default()
    };
    let result = eframe::run_native(
        camdeck_app::brand::APP_NAME,
        options,
        Box::new(move |cc| {
            let ctx = cc.egui_ctx.clone();
            // The tray icon comes first: without one a hidden window could not be reopened.
            let tray_wake = ctx.clone();
            let tray = match camdeck_app::tray::TrayIcon::spawn(
                state.settings.notifications.enabled,
                Box::new(move || tray_wake.request_repaint()),
            ) {
                Ok(t) => Some(t),
                Err(e) => {
                    tracing::warn!(error = %e, "Windows tray icon not created");
                    None
                }
            };
            let start_minimized = camdeck_app::tray::start_hidden(start_minimized, tray.is_some());
            if start_minimized {
                camdeck_app::tray::minimize_hidden_window(cc);
            }
            i18n::install_fonts(&ctx);
            camdeck_app::ui::theme::install(&ctx);
            camdeck_app::ui::map::install(&ctx);
            camdeck_app::ui::theme::sync_theme(&ctx, state.settings.theme);
            camdeck_app::ui::theme::sync_accent(&ctx, state.settings.accent);
            let wake = ctx.clone();
            shell.set_wake(Box::new(move || wake.request_repaint()));
            let hidden_to_tray = Arc::new(AtomicBool::new(start_minimized));
            let explicit_quit = Arc::new(AtomicBool::new(false));
            let repaint = ctx.clone();
            let throttled_repaint = ctx.clone();
            let eco_flag = rt.eco.clone();
            let hidden_for_repaint = Arc::clone(&hidden_to_tray);
            rt.repaint = Arc::new(move || {
                if eco_flag.load(Ordering::Relaxed) || hidden_for_repaint.load(Ordering::Relaxed) {
                    throttled_repaint.request_repaint_after(camdeck_app::eco::REPAINT_INTERVAL);
                } else {
                    repaint.request_repaint();
                }
            });
            let toast_repaint = ctx.clone();
            camdeck_app::notify_toast::set_wake_fn(Box::new(move || {
                toast_repaint.request_repaint()
            }));
            let front = ctx.clone();
            let hidden_for_activate = Arc::clone(&hidden_to_tray);
            rt.activate = Some(Box::new(move || {
                hidden_for_activate.store(false, Ordering::Release);
                front.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                front.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                front.send_viewport_cmd(egui::ViewportCommand::Focus);
                front.request_repaint();
            }));
            let closer = ctx.clone();
            let quit_flag = Arc::clone(&explicit_quit);
            rt.quit = Some(Box::new(move || {
                quit_flag.store(true, Ordering::Release);
                closer.send_viewport_cmd(egui::ViewportCommand::Close);
                closer.request_repaint();
            }));
            // 6. The first `ui` call paints the skeleton; tiles and bridges follow.
            let mut app = CamDeckApp::new(
                state,
                rt,
                Some(discovery as Arc<dyn Discovery>),
                Some(tokio),
                Some(shell),
                exe_dir,
            );
            app.set_tray_flags(hidden_to_tray, explicit_quit);
            if let Some(tray) = tray {
                app.attach_tray(tray);
            }
            app.start_mcp();
            app.offer_import(&import::studio_roots());
            let pad_wake = ctx.clone();
            app.ui.pad.attach(Box::new(
                camdeck_app::gamepad::gilrs_source::GilrsSource::spawn(move || {
                    pad_wake.request_repaint()
                }),
            ));
            if start_minimized {
                ctx.request_repaint();
            }
            Ok(match perf_report {
                Some(path) => Box::new(perf::start(path, app)),
                None => Box::new(app),
            })
        }),
    )
    .map_err(|e| anyhow::anyhow!("window: {e}"));
    // A clean exit stamps the marker so events seen just before closing are not "missed".
    if let Err(e) = notify_toast::write_seen_marker(&seen_path, std::time::SystemTime::now()) {
        tracing::debug!(error = %e, "notify-seen marker not written on exit");
    }
    result
}
