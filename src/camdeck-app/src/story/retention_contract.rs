use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use camdeck_core::ids::DeviceId;
use camdeck_sitemap::RETENTION;

use super::*;

fn confirmed_track() -> (AppState, DeviceId, Hub, Instant) {
    let id = DeviceId::lan("gate");
    let mut state = state_with(std::slice::from_ref(&id), vehicles_only());
    state.settings.detection.story_appearance = true;
    let mut hub = Hub::default();
    let start = Instant::now();
    let mut last_tracked = start;
    for i in 0..8 {
        last_tracked = start + FAST * i;
        hub.feed(&state, &id, feed_of(&[person_at(0.2)]), last_tracked);
    }
    assert!(has_track(&hub, &state, last_tracked));
    assert!(hub.held_hists() > 0);
    (state, id, hub, start)
}

fn has_track(hub: &Hub, state: &AppState, now: Instant) -> bool {
    hub.prediction_cameras(state, now)
        .any(|camera| camera.tracker.ids().next().is_some())
}

fn advance_story(state: &AppState, hub: &mut Hub, now: Instant) -> Option<Duration> {
    let ctx = eframe::egui::Context::default();
    let delays = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&delays);
    ctx.set_request_repaint_callback(move |info| recorded.lock().unwrap().push(info.delay));
    crate::ui::story_tick::advance_hub(state, hub, &ctx, now, None);
    delays.lock().unwrap().first().copied()
}

#[test]
fn slow_frames_clear_history_but_do_not_extend_track_retention() {
    let _turn = serial();
    let (state, id, mut hub, born) = confirmed_track();
    let last_tracked = born + FAST * 7;

    hub.feed(
        &state,
        &id,
        feed_of(&[person_at(0.2)]),
        last_tracked + Duration::from_secs(3),
    );
    assert_eq!(hub.held_hists(), 0, "a slow frame releases held history");

    let before_expiry = born + RETENTION - Duration::from_secs(1);
    let wake = advance_story(&state, &mut hub, before_expiry);
    assert!(wake.is_some_and(|delay| delay <= Duration::from_secs(1)));
    assert!(has_track(&hub, &state, before_expiry));

    let at_expiry = born + RETENTION;
    assert_eq!(
        advance_story(&state, &mut hub, at_expiry),
        Some(FAST),
        "the retained camera still wakes for its last captured histogram"
    );
    assert!(!has_track(&hub, &state, at_expiry));
    assert_eq!(hub.held_hists(), 0);

    let after_expiry = at_expiry + Duration::from_secs(1);
    advance_story(&state, &mut hub, after_expiry);
    assert!(!has_track(&hub, &state, after_expiry));
    assert_eq!(hub.held_hists(), 0);
}

#[test]
fn a_silent_camera_keeps_history_until_track_retention_expires() {
    let _turn = serial();
    let (state, _id, mut hub, born) = confirmed_track();
    let before_expiry = born + RETENTION - Duration::from_secs(1);

    let wake = advance_story(&state, &mut hub, before_expiry);
    assert!(wake.is_some_and(|delay| delay <= Duration::from_secs(1)));
    assert!(has_track(&hub, &state, before_expiry));
    assert!(hub.held_hists() > 0);

    let at_expiry = born + RETENTION;
    assert_eq!(
        advance_story(&state, &mut hub, at_expiry),
        Some(FAST),
        "the retained camera still wakes for its last captured histogram"
    );
    assert!(!has_track(&hub, &state, at_expiry));
    assert!(
        hub.held_hists() > 0,
        "the last appearance has its own retention clock"
    );

    let histogram_expiry = born + FAST * 7 + RETENTION;
    advance_story(&state, &mut hub, histogram_expiry);
    assert_eq!(hub.held_hists(), 0);
}

#[test]
fn removing_a_camera_drops_its_track_on_the_next_tick() {
    let _turn = serial();
    let (mut state, id, mut hub, last_tracked) = confirmed_track();
    assert!(has_track(&hub, &state, last_tracked));

    state.cameras.retain(|camera| camera.id != id);
    advance_story(&state, &mut hub, last_tracked + Duration::from_millis(1));

    assert!(!has_track(
        &hub,
        &state,
        last_tracked + Duration::from_millis(1)
    ));
    assert_eq!(hub.held_hists(), 0);
}

#[test]
fn an_empty_hub_does_not_request_a_repaint() {
    let _turn = serial();
    let id = DeviceId::lan("gate");
    let mut state = state_with(std::slice::from_ref(&id), vehicles_only());
    state.settings.detection.story_tracking = true;
    assert_eq!(
        advance_story(&state, &mut Hub::default(), Instant::now()),
        None
    );
}

#[test]
fn feeding_the_first_item_into_an_empty_hub_requests_its_wakeup() {
    let _turn = serial();
    let id = DeviceId::lan("gate");
    let state = state_with(std::slice::from_ref(&id), vehicles_only());
    let mut hub = Hub::default();
    let ctx = eframe::egui::Context::default();
    let delays = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&delays);
    ctx.set_request_repaint_callback(move |info| recorded.lock().unwrap().push(info.delay));

    let now = Instant::now();
    hub.feed(&state, &id, Feed::default(), now);
    crate::ui::story_tick::request_story_wakeup(&hub, &ctx, now, None);

    let delay = delays.lock().unwrap()[0];
    assert!(
        delay > RETENTION - Duration::from_secs(1) && delay <= RETENTION,
        "the first feed schedules its retained camera expiry: {delay:?}"
    );
}

#[test]
fn pending_outcome_and_one_millisecond_floor_have_bounded_wakeups() {
    let _turn = serial();
    let ctx = eframe::egui::Context::default();
    let delays = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&delays);
    ctx.set_request_repaint_callback(move |info| recorded.lock().unwrap().push(info.delay));
    let hub = Hub::default();

    crate::ui::story_tick::request_story_wakeup(
        &hub,
        &ctx,
        Instant::now(),
        Some(Duration::from_secs(7)),
    );
    crate::ui::story_tick::request_story_wakeup(&hub, &ctx, Instant::now(), Some(Duration::ZERO));

    let wakeups = delays.lock().unwrap();
    assert_eq!(wakeups.len(), 2);
    assert!(wakeups[0] > Duration::from_millis(1) && wakeups[0] <= Duration::from_secs(7));
    assert_eq!(wakeups[1], Duration::from_millis(1));
}

#[test]
fn hub_and_pending_expiry_choose_the_earlier_wakeup_in_both_orders() {
    let _turn = serial();
    let id = DeviceId::lan("gate");
    let mut state = state_with(std::slice::from_ref(&id), vehicles_only());
    state.settings.detection.story_tracking = true;
    let at = Instant::now();
    let mut hub = Hub::default();
    hub.feed(&state, &id, Feed::default(), at);
    let ctx = eframe::egui::Context::default();
    let delays = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&delays);
    ctx.set_request_repaint_callback(move |info| recorded.lock().unwrap().push(info.delay));

    crate::ui::story_tick::request_story_wakeup(&hub, &ctx, at, Some(Duration::from_secs(7)));
    assert_eq!(*delays.lock().unwrap(), vec![Duration::from_secs(7)]);
    let ctx = eframe::egui::Context::default();
    let delays = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&delays);
    ctx.set_request_repaint_callback(move |info| recorded.lock().unwrap().push(info.delay));
    crate::ui::story_tick::request_story_wakeup(
        &hub,
        &ctx,
        at + RETENTION - Duration::from_secs(7),
        Some(Duration::from_secs(600)),
    );

    assert_eq!(*delays.lock().unwrap(), vec![Duration::from_secs(7)]);
}

#[test]
fn pending_story_expiry_is_scheduled_when_tracking_is_off() {
    let _turn = serial();
    let id = DeviceId::lan("gate");
    let mut state = state_with(std::slice::from_ref(&id), vehicles_only());
    state.settings.detection.story_tracking = false;
    let ctx = eframe::egui::Context::default();
    let delays = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&delays);
    ctx.set_request_repaint_callback(move |info| recorded.lock().unwrap().push(info.delay));

    crate::ui::story_tick::advance_hub(
        &state,
        &mut Hub::default(),
        &ctx,
        Instant::now(),
        Some(Duration::from_secs(7)),
    );

    assert_eq!(*delays.lock().unwrap(), vec![Duration::from_secs(7)]);
}

#[test]
fn settings_sync_does_not_tick_and_feed_uses_its_frame_time() {
    let _turn = serial();
    let id = DeviceId::lan("gate");
    let mut state = state_with(std::slice::from_ref(&id), vehicles_only());
    state.settings.detection.story_appearance = true;
    let mut hub = Hub::default();
    let start = Instant::now() - RETENTION - Duration::from_secs(5);
    let mut last_tracked = start;
    for frame in 0..8 {
        last_tracked = start + FAST * frame;
        hub.feed(&state, &id, feed_of(&[person_at(0.2)]), last_tracked);
    }
    let original = hub
        .prediction_cameras(&state, last_tracked)
        .flat_map(|camera| camera.tracker.ids())
        .next()
        .expect("the fixture has a confirmed track");

    assert!(hub.follow_settings(&state));
    assert_eq!(
        hub.prediction_cameras(&state, Instant::now())
            .flat_map(|camera| camera.tracker.ids())
            .next(),
        Some(original),
        "settings sync alone does not age the hub"
    );

    let frame_time = last_tracked + RETENTION;
    hub.feed(&state, &id, feed_of(&[person_at(0.2)]), frame_time);
    let updated = hub
        .prediction_cameras(&state, frame_time)
        .flat_map(|camera| camera.tracker.ids())
        .next();
    assert_ne!(
        updated,
        Some(original),
        "the frame timestamp expires the old track"
    );
}

#[test]
fn silent_camera_expires_and_its_next_frame_starts_fresh() {
    let _turn = serial();
    let (state, id, mut hub, born) = confirmed_track();
    let key = key_of(&state, &id);
    let before_expiry = born + RETENTION - Duration::from_secs(1);
    advance_story(&state, &mut hub, before_expiry);
    assert!(hub.camera_keys().any(|camera| camera == &key));

    let at_expiry = born + RETENTION;
    advance_story(&state, &mut hub, at_expiry);
    assert!(!has_track(&hub, &state, at_expiry));
    assert!(
        hub.camera_keys().any(|camera| camera == &key),
        "the camera shell outlives the track's earlier birth boundary"
    );

    let camera_expiry = born + FAST * 7 + RETENTION;
    advance_story(&state, &mut hub, camera_expiry);
    assert!(!hub.camera_keys().any(|camera| camera == &key));
    hub.feed(
        &state,
        &id,
        feed_of(&[person_at(0.2)]),
        camera_expiry + Duration::from_millis(250),
    );
    assert!(
        !hub.degraded(&key),
        "the expired gap is not a frame interval"
    );
}
