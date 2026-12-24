//! The engine's steps without a window.

use std::path::Path;
use std::sync::Arc;

use camdeck_config::model::Config;
use camdeck_config::paths::DataDir;
use camdeck_config::store::ConfigStore;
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
    use std::time::{Duration, Instant};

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
