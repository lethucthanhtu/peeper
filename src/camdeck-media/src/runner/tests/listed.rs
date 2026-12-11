//! Tests of a tile whose camera the provider's device list reports as offline or online.

use super::*;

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
