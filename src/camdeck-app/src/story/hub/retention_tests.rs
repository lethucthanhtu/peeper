use std::time::{Duration, Instant};

use camdeck_sitemap::{Hist, RETENTION, TrackId, ZoneKind};

use super::*;
use crate::story::tests::{add_story, feed_of, person_at, serial, state_with, vehicles_only};

fn hist(gray: u8) -> Hist {
    let data = vec![gray; 16 * 16 * 4];
    Hist::from_bgra(&data, 16, 16, 64, [0.0, 0.0, 1.0, 1.0])
        .expect("synthetic pixels have a histogram")
}

#[test]
fn tick_expires_histograms_even_while_the_camera_stays_live() {
    let _turn = serial();
    let id = DeviceId::lan("gate");
    let mut state = state_with(std::slice::from_ref(&id), vehicles_only());
    state.settings.detection.story_appearance = true;
    let mut hub = Hub::default();
    let at = Instant::now();
    hub.feed(&state, &id, Feed::default(), at);
    let key = key_of(&state, &id);
    let expiry = at + RETENTION;
    let track = TrackId::fresh();
    let cam = hub.cams.get_mut(&key).expect("feed created the camera");
    cam.last = expiry - Duration::from_secs(1);
    cam.hists.insert(track, hist(128), at);

    assert_eq!(
        hub.next_expiry(at + Duration::from_secs(2)),
        Some(RETENTION - Duration::from_secs(2)),
        "the histogram is the earliest retained item"
    );
    hub.tick(&state, expiry);

    assert!(hub.camera_keys().any(|camera| camera == &key));
    assert_eq!(hub.held_hists(), 0);
}

#[test]
fn an_ended_tracks_appearance_expires_from_its_capture_time() {
    let _turn = serial();
    let id = DeviceId::lan("gate");
    let mut state = state_with(std::slice::from_ref(&id), vehicles_only());
    state.settings.detection.story_appearance = true;
    let mut hub = Hub::default();
    let captured = Instant::now();
    let mut first = feed_of(&[person_at(0.2)]);
    first.seen[0].hist = Some(hist(0));
    hub.feed(&state, &id, first, captured);
    let mut second = feed_of(&[person_at(0.2)]);
    second.seen[0].hist = Some(hist(255));
    hub.feed(&state, &id, second, captured + Duration::from_millis(250));
    let track = hub
        .cams
        .get(&key_of(&state, &id))
        .and_then(|cam| cam.tracker.ids().next())
        .expect("the second frame confirms a track");

    let mut end_observation = captured + Duration::from_millis(750);
    let end_after = captured + Duration::from_millis(3750);
    while end_observation <= end_after {
        hub.feed(&state, &id, feed_of(&[]), end_observation);
        end_observation += Duration::from_millis(500);
    }
    assert!(
        hub.engine.appearance_mut().get(track).is_some(),
        "ending a track transfers its last captured histogram"
    );

    let before_expiry = captured + Duration::from_millis(250) + RETENTION - Duration::from_secs(1);
    let wake = hub
        .engine
        .next_expiry(before_expiry)
        .expect("the retained appearance has a deadline");
    assert!(wake > Duration::from_millis(1) && wake <= Duration::from_secs(1));
    assert_eq!(wake, Duration::from_secs(1));

    hub.tick(&state, captured + Duration::from_millis(250) + RETENTION);
    assert!(
        hub.engine.appearance_mut().get(track).is_none(),
        "the histogram expires 600 seconds after capture, not after track end"
    );
}

#[test]
fn a_started_tracks_appearance_expires_from_its_capture_time() {
    let _turn = serial();
    let id = DeviceId::lan("gate");
    let mut state = state_with(std::slice::from_ref(&id), vehicles_only());
    state.settings.detection.story_appearance = true;
    let mut hub = Hub::default();
    let captured = Instant::now();
    let mut first = feed_of(&[person_at(0.2)]);
    first.seen[0].hist = Some(hist(0));
    hub.feed(&state, &id, first, captured);

    let confirmation = captured + Duration::from_millis(250);
    let mut second = feed_of(&[person_at(0.2)]);
    second.seen[0].hist = None;
    hub.feed(&state, &id, second, confirmation);
    let track = hub
        .cams
        .get(&key_of(&state, &id))
        .and_then(|cam| cam.tracker.ids().next())
        .expect("the second frame confirms a track");
    assert!(
        hub.engine.appearance_mut().get(track).is_some(),
        "the start keeps the first frame's histogram"
    );

    hub.tick(&state, captured + RETENTION);
    assert!(
        hub.engine.appearance_mut().get(track).is_none(),
        "a started track expires its appearance from capture, not confirmation"
    );
}

#[test]
fn camera_last_frame_wakeup_has_lower_and_upper_bounds() {
    let _turn = serial();
    let id = DeviceId::lan("gate");
    let state = state_with(std::slice::from_ref(&id), vehicles_only());
    let mut hub = Hub::default();
    let at = Instant::now();
    hub.feed(&state, &id, Feed::default(), at);

    let delay = hub
        .next_expiry(at + RETENTION - Duration::from_secs(1))
        .expect("camera has a retention deadline");
    assert!(delay > Duration::from_millis(1) && delay <= Duration::from_secs(1));
    assert_eq!(delay, Duration::from_secs(1));
    assert_eq!(hub.next_expiry(at + RETENTION), None);
}

#[test]
fn birth_expiry_ends_one_track_and_keeps_new_track_appearance_separate() {
    let _turn = serial();
    let id = DeviceId::lan("gate");
    let mut state = state_with(std::slice::from_ref(&id), vehicles_only());
    state.settings.detection.story_appearance = true;
    let mut hub = Hub::default();
    let start = Instant::now();
    hub.follow_settings(&state);
    let mut feed = feed_of(&[person_at(0.2)]);
    feed.seen[0].hist = Some(hist(0));
    let mut old_id = None;
    for frame in 0..=2401u64 {
        let now = start + Duration::from_millis(frame * 250);
        let mut current_feed = feed.clone();
        if now >= start + RETENTION {
            current_feed.seen[0].hist = Some(hist(255));
        }
        hub.feed(&state, &id, current_feed, now);
        let current = hub
            .prediction_cameras(&state, now)
            .flat_map(|camera| camera.tracker.ids())
            .next()
            .expect("person remains visible");
        if old_id.is_none() {
            old_id = Some(current);
        }
        if now >= start + RETENTION {
            assert_ne!(current, old_id.expect("original identity was captured"));
        }
    }
    let old_id = old_id.expect("the first observation created a track");
    let new_id = hub
        .prediction_cameras(&state, start + RETENTION + Duration::from_millis(250))
        .flat_map(|camera| camera.tracker.ids())
        .next()
        .expect("visible person has a fresh identity after retention");

    assert_ne!(old_id, new_id);
    assert!(
        hub.stories().is_empty(),
        "retention expiry is not a camera exit and opens no story"
    );
    let appearances = hub.engine.appearance_mut();
    assert!(
        appearances.get(old_id).is_none(),
        "the expired identity's appearance is not carried forward"
    );
    assert!(
        appearances.get(new_id).is_none(),
        "a retention successor does not become a new appearance identity"
    );

    let newest = start + RETENTION + Duration::from_millis(250);
    hub.feed(
        &state,
        &id,
        feed,
        start + RETENTION - Duration::from_secs(1),
    );
    assert_eq!(
        hub.cams.get(&key_of(&state, &id)).unwrap().last,
        newest,
        "an older pending frame cannot rewind the camera clock"
    );
}

#[test]
fn retention_rebirth_is_not_a_cross_camera_arrival_but_a_real_arrival_is() {
    let _turn = serial();
    let ids = [DeviceId::lan("source"), DeviceId::lan("target")];
    let state = state_with(&ids, vehicles_only());
    let mut hub = Hub::default();
    let start = Instant::now() - RETENTION - Duration::from_secs(1);
    let target = &ids[1];
    for frame in 0..=2399u64 {
        let foot = 0.2 + 0.6 * frame as f32 / 2399.0;
        hub.feed(
            &state,
            target,
            feed_of(&[person_at(foot)]),
            start + Duration::from_millis(250 * frame),
        );
    }
    let story_at = start + RETENTION - Duration::from_millis(500);
    let candidate_story = add_story(&mut hub, &state, &ids[0], story_at);
    let key = key_of(&state, target);
    let zones_before = hub
        .engine
        .zones()
        .zones(&camdeck_sitemap::ViewKey {
            camera: key.clone(),
            view: View::Home,
        })
        .len();
    let transit_before = hub.engine.transit().stats();
    let zones_before_snapshot = hub
        .engine
        .zones()
        .zones(&camdeck_sitemap::ViewKey {
            camera: key.clone(),
            view: View::Home,
        })
        .to_vec();
    assert!(
        !zones_before_snapshot.iter().any(|zone| {
            zone.kind == ZoneKind::Entry
                && (zone.centre[0] - 0.55).abs() < 1e-4
                && (zone.centre[1] - 0.8).abs() < 1e-4
        }),
        "the later arrival point has no entry zone before the real arrival"
    );
    hub.feed(
        &state,
        target,
        feed_of(&[person_at(0.8)]),
        start + RETENTION,
    );
    hub.feed(
        &state,
        target,
        feed_of(&[person_at(0.8)]),
        start + RETENTION + Duration::from_millis(250),
    );
    assert_eq!(
        hub.engine
            .zones()
            .zones(&camdeck_sitemap::ViewKey {
                camera: key.clone(),
                view: View::Home,
            })
            .len(),
        zones_before,
        "a retention cut does not create another entry zone"
    );
    assert_eq!(
        hub.engine.transit().stats(),
        transit_before,
        "a retention successor does not teach a transit"
    );
    assert_eq!(hub.stories().iter().filter(|story| story.linked).count(), 0);
    assert!(
        hub.stories()
            .iter()
            .any(|story| story.id == candidate_story && !story.linked),
        "the second camera's candidate story remains open"
    );

    for frame in 2..=14u64 {
        hub.feed(
            &state,
            target,
            Feed::default(),
            start + RETENTION + Duration::from_millis(250 * frame),
        );
    }
    hub.feed(
        &state,
        target,
        feed_of(&[person_at(0.5)]),
        start + RETENTION + Duration::from_millis(3750),
    );
    hub.feed(
        &state,
        target,
        feed_of(&[person_at(0.5)]),
        start + RETENTION + Duration::from_millis(4000),
    );
    let zones_after = hub.engine.zones().zones(&camdeck_sitemap::ViewKey {
        camera: key.clone(),
        view: View::Home,
    });
    assert!(
        zones_after.iter().any(|zone| {
            zone.kind == ZoneKind::Entry
                && (zone.centre[0] - 0.55).abs() < 1e-4
                && (zone.centre[1] - 0.8).abs() < 1e-4
                && !zones_before_snapshot.iter().any(|old| old.id == zone.id)
        }),
        "a new person creates a new entry zone at its start point"
    );
    assert!(
        hub.stories()
            .iter()
            .any(|story| story.id == candidate_story && story.linked),
        "a real arrival links to the open candidate story"
    );
    assert!(
        hub.engine.transit().stats().len() > transit_before.len(),
        "a real arrival teaches a transit"
    );
}

#[test]
fn an_older_twin_frame_does_not_rewind_open_story_time() {
    let _turn = serial();
    use crate::names::VendorInfo;

    let lan = DeviceId::lan("gate");
    let cloud = DeviceId::bridge("ezviz", "CLOUD1");
    let mut state = state_with(&[lan.clone(), cloud.clone()], vehicles_only());
    for id in [&lan, &cloud] {
        state.names.insert(
            id.clone(),
            VendorInfo {
                serial: Some("SYNTH0001".to_owned()),
                ..VendorInfo::default()
            },
        );
    }
    let now = Instant::now();
    let mut hub = Hub::default();
    hub.feed(&state, &lan, Feed::default(), now);
    let story_id = add_story(&mut hub, &state, &lan, now - Duration::from_secs(10));
    hub.tick(&state, now);
    let elapsed_before = hub
        .stories()
        .iter()
        .find(|story| story.id == story_id)
        .expect("the fixture has an open story")
        .elapsed_s;

    hub.feed(
        &state,
        &cloud,
        Feed::default(),
        now - Duration::from_secs(5),
    );

    let elapsed_after = hub
        .stories()
        .iter()
        .find(|story| story.id == story_id)
        .expect("the delayed twin frame cannot close the story")
        .elapsed_s;
    assert_eq!(elapsed_after, elapsed_before);
}

#[test]
fn turning_tracking_off_clears_orphaned_appearance_data() {
    let _turn = serial();
    let id = DeviceId::lan("gate");
    let mut state = state_with(std::slice::from_ref(&id), vehicles_only());
    state.settings.detection.story_appearance = true;
    let mut hub = Hub::default();
    let at = Instant::now();
    let mut first = feed_of(&[person_at(0.2)]);
    first.seen[0].hist = Some(hist(0));
    hub.feed(&state, &id, first, at);
    let mut second = feed_of(&[person_at(0.2)]);
    second.seen[0].hist = Some(hist(255));
    hub.feed(&state, &id, second, at + Duration::from_millis(250));
    assert_eq!(hub.engine.appearance_mut().len(), 1);

    hub.cams.clear();
    hub.stories.clear();
    state.settings.detection.story_tracking = false;
    assert!(!hub.follow_settings(&state));
    assert!(hub.engine.appearance_mut().is_empty());
}
