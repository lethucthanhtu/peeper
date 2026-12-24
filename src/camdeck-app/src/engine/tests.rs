//! The engine's steps without a window.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use camdeck_config::model::{CameraConfig, Config};
use camdeck_config::paths::DataDir;
use camdeck_config::store::ConfigStore;
use camdeck_core::ids::{PresetKey, ProviderId};
use camdeck_core::secret::{InMemorySecretStore, SecretStore};
use camdeck_lan::provider::LanProvider;

use super::*;

pub(crate) fn runtime(tokio: &tokio::runtime::Runtime, home: &Path) -> Runtime {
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

pub(crate) fn tokio_rt() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .expect("runtime")
}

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

#[test]
fn an_event_toast_opens_that_event() {
    let launch = crate::notify_toast::event_launch("cam-1", "al-7");
    assert!(matches!(
        toast_activation(launch),
        Msg::ToastEventActivated(d, a)
            if d == DeviceId::new("cam-1") && a.as_str() == "al-7"
    ));
    // A malformed event launch is only a camera id: it focuses, never opens an event.
    assert!(matches!(
        toast_activation("peeper:event:cam-1".to_string()),
        Msg::ToastActivated(_)
    ));
}

/// Startup runs one step per pump, then a message from the background reaches the reducer and
/// its effect runs, all with no window.
#[test]
fn pump_starts_the_app_and_carries_out_a_background_message_without_a_window() {
    use std::sync::atomic::{AtomicBool, Ordering};

    let tokio = tokio_rt();
    let home = tempfile::tempdir().unwrap();
    let mut rt = runtime(&tokio, home.path());
    let activated = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&activated);
    rt.activate = Some(Box::new(move || flag.store(true, Ordering::Release)));
    let mut config = Config::default();
    // The update ticker fires at once: the test must not look for updates online.
    config.updates.auto_check = false;
    let state = AppState::new(rt.config.data_dir(), &config, Default::default());
    let mut engine = Engine::new(state, rt, None, None, home.path().to_path_buf());
    let window = eco::Window::default();

    assert_eq!(engine.phase, Phase::Skeleton);
    engine.rt.post_after(Duration::ZERO, Msg::ShellActivate);
    engine.pump(window);
    assert_eq!(engine.phase, Phase::TilesStarted);
    engine.pump(window);
    assert_eq!(engine.phase, Phase::Running);
    assert!(
        !activated.load(Ordering::Acquire),
        "messages wait until startup is done"
    );

    let deadline = Instant::now() + Duration::from_secs(5);
    while !activated.load(Ordering::Acquire) {
        assert!(
            Instant::now() < deadline,
            "the message never reached its effect"
        );
        engine.pump(window);
        std::thread::sleep(Duration::from_millis(5));
    }
    engine.rt.shutdown();
}

const HIDDEN: eco::Window = eco::Window {
    hidden: true,
    unfocused: true,
};
const SHOWN: eco::Window = eco::Window {
    hidden: false,
    unfocused: false,
};

/// An engine that finished startup, with no cameras and Eco on or off.
fn running_engine(tokio: &tokio::runtime::Runtime, home: &Path, eco_on: bool) -> Engine {
    let mut config = Config::default();
    // The update ticker fires at once: the test must not look for updates online.
    config.updates.auto_check = false;
    config.performance.eco = eco_on;
    let rt = runtime(tokio, home);
    let state = AppState::new(rt.config.data_dir(), &config, Default::default());
    let mut engine = Engine::new(state, rt, None, None, home.to_path_buf());
    engine.pump(SHOWN);
    engine.pump(SHOWN);
    assert_eq!(engine.phase, Phase::Running);
    engine
}

/// The trim itself runs on its own thread and leaves no trace, so this checks that the pump
/// took the one trim this spell allows.
#[test]
fn a_hidden_pump_takes_the_eco_trim_that_is_due() {
    let tokio = tokio_rt();
    let home = tempfile::tempdir().unwrap();
    let mut engine = running_engine(&tokio, home.path(), true);
    let now = Instant::now();
    // The window went away long enough ago: the next look at the trimmer trims.
    assert!(!engine.trimmer.due(now - eco::TRIM_AWAY, true, true));

    engine.pump(HIDDEN);

    // By then both the away trim and the settle trim are due, unless the pump trimmed.
    assert!(
        !engine.trimmer.due(now + eco::TRIM_SETTLE, true, true),
        "the pump left the due trim untaken"
    );
    engine.rt.shutdown();
}

/// Eco parks the day's event list while the window is away; the pump that sees the window
/// again asks for it, and the runtime answers.
#[test]
fn the_pump_that_sees_the_window_again_sends_the_parked_fetch() {
    use crate::day_events::Load;

    let tokio = tokio_rt();
    let home = tempfile::tempdir().unwrap();
    let mut engine = running_engine(&tokio, home.path(), true);
    // Added after startup, so no tile runs and the fetch finds no device to connect to.
    let device = DeviceId::new("lan:test");
    let mut config = Config::default();
    config.updates.auto_check = false;
    config.performance.eco = true;
    config.camera.push(CameraConfig::new(
        device.clone(),
        "Front",
        ProviderId::lan(),
        PresetKey::new("generic"),
        "192.0.2.10",
    ));
    engine.state = AppState::new(engine.rt.config.data_dir(), &config, Default::default());
    let day = 1_700_000_000;

    engine.pump(HIDDEN);
    engine.dispatch(vec![Msg::OpenPlayback {
        device: device.clone(),
        day: (2026, 11, 24),
        day_start_unix: day,
    }]);
    engine.pump(HIDDEN);
    assert_eq!(engine.state.day_events.load(&device, day), Load::Idle);

    // The only worker thread waits here, so the answer cannot arrive before the check.
    let (release, gate) = std::sync::mpsc::channel::<()>();
    tokio.spawn(async move {
        let _ = gate.recv();
    });
    engine.pump(SHOWN);
    assert_eq!(engine.state.day_events.load(&device, day), Load::Loading);

    drop(release);
    let deadline = Instant::now() + Duration::from_secs(5);
    while engine.state.day_events.load(&device, day) == Load::Loading {
        assert!(Instant::now() < deadline, "the fetch was never answered");
        engine.pump(SHOWN);
        std::thread::sleep(Duration::from_millis(5));
    }
    engine.rt.shutdown();
}

/// The Eco action goes through the action registry and the reducer to the flag the runtime's
/// workers read, and into the saved config.
#[test]
fn a_dispatched_action_reaches_the_runtime() {
    use std::sync::atomic::Ordering;

    use crate::actions::{ActionId, dispatch};

    let tokio = tokio_rt();
    let home = tempfile::tempdir().unwrap();
    let mut engine = running_engine(&tokio, home.path(), false);
    assert!(!engine.rt.eco.load(Ordering::Relaxed));

    let view = dispatch::View {
        state: &engine.state,
        selected: None,
        menu: None,
    };
    let msgs = dispatch::run(ActionId::Eco, &view).msgs;
    engine.dispatch(msgs);

    assert!(engine.rt.eco.load(Ordering::Relaxed));
    assert!(engine.rt.config.load_config().value.performance.eco);
    engine.rt.shutdown();
}
