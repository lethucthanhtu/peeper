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
    (state, id, hub, last_tracked)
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
    crate::ui::story_tick::advance_story(state, hub, &ctx, now);
    delays.lock().unwrap().first().copied()
}

#[test]
fn slow_frames_clear_history_but_do_not_extend_track_retention() {
    let _turn = serial();
    let (state, id, mut hub, last_tracked) = confirmed_track();

    hub.feed(
        &state,
        &id,
        feed_of(&[person_at(0.2)]),
        last_tracked + Duration::from_secs(3),
    );
    assert_eq!(hub.held_hists(), 0, "a slow frame releases held history");

    let before_expiry = last_tracked + RETENTION - Duration::from_secs(1);
    let wake = advance_story(&state, &mut hub, before_expiry);
    assert!(wake.is_some_and(|delay| delay <= Duration::from_secs(1)));
    assert!(has_track(&hub, &state, before_expiry));

    let at_expiry = last_tracked + RETENTION;
    assert_eq!(
        advance_story(&state, &mut hub, at_expiry),
        Some(Duration::from_secs(3)),
        "the slow frame still leaves a camera expiry pending"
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
    let (state, _id, mut hub, last_tracked) = confirmed_track();
    let before_expiry = last_tracked + RETENTION - Duration::from_secs(1);

    let wake = advance_story(&state, &mut hub, before_expiry);
    assert!(wake.is_some_and(|delay| delay <= Duration::from_secs(1)));
    assert!(has_track(&hub, &state, before_expiry));
    assert!(hub.held_hists() > 0);

    let at_expiry = last_tracked + RETENTION;
    assert_eq!(advance_story(&state, &mut hub, at_expiry), None);
    assert!(!has_track(&hub, &state, at_expiry));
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
fn story_expiry_advances_while_playback_owns_the_grid() {
    let _turn = serial();
    let (mut state, ids, mut hub, started) = trained_open_story();
    state.settings.eco = true;
    state.playback = Some(crate::state::PlaybackState {
        device: ids[0].clone(),
        day: (2026, 12, 26),
        day_start_unix: 0,
        status: crate::state::PlaybackStatus::Ready,
        segments: Vec::new(),
        playing: None,
        request_id: 1,
        cloud_segments: Vec::new(),
        alarm_unix: None,
        paused: None,
        selection: None,
        open_gen: 1,
    });

    let story_age = Duration::from_secs_f32(
        hub.stories()
            .first()
            .expect("the fixture has an open story")
            .elapsed_s,
    );
    let expires = started + RETENTION.saturating_sub(story_age);
    let before_expiry = expires - Duration::from_secs(1);
    let wake = advance_story(&state, &mut hub, before_expiry);
    assert!(wake.is_some());
    assert!(
        hub.stories()
            .iter()
            .any(|story| story.state != camdeck_sitemap::StoryState::Ended)
    );

    state.cameras.clear();
    let at_expiry = expires;
    assert_eq!(advance_story(&state, &mut hub, at_expiry), None);
    assert!(
        hub.stories()
            .iter()
            .all(|story| story.state == camdeck_sitemap::StoryState::Ended)
    );
}

#[test]
fn an_empty_hub_does_not_request_a_repaint() {
    let _turn = serial();
    let id = DeviceId::lan("gate");
    let state = state_with(std::slice::from_ref(&id), vehicles_only());
    assert_eq!(
        advance_story(&state, &mut Hub::default(), Instant::now()),
        None
    );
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
    let (state, id, mut hub, last_tracked) = confirmed_track();
    let key = key_of(&state, &id);
    let before_expiry = last_tracked + RETENTION - Duration::from_secs(1);
    advance_story(&state, &mut hub, before_expiry);
    assert!(hub.camera_keys().any(|camera| camera == &key));

    let at_expiry = last_tracked + RETENTION;
    advance_story(&state, &mut hub, at_expiry);
    assert!(!hub.camera_keys().any(|camera| camera == &key));

    hub.feed(
        &state,
        &id,
        feed_of(&[person_at(0.2)]),
        at_expiry + Duration::from_millis(250),
    );
    assert!(
        !hub.degraded(&key),
        "the expired gap is not a frame interval"
    );
}
