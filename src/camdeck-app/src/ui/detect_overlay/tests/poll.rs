use std::time::{Duration, Instant};

use super::*;
use crate::detect::worker::{Detector, file_loader};

#[test]
fn first_offered_frame_has_a_story_wakeup_before_worker_submission() {
    let (mut state, id) = state_with(motion(), true);
    state.settings.detection.story_tracking = true;
    let mut detect = DetectUi::default();
    let ctx = egui::Context::default();
    let delays = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let recorded = std::sync::Arc::clone(&delays);
    ctx.set_request_repaint_callback(move |info| recorded.lock().unwrap().push(info.delay));

    assert!(detect.offer_in_with_wakeup(
        &state.settings.detection,
        state.settings.eco,
        &id,
        test_frame(),
        DetectView::default(),
        &ctx,
    ));
    detect.push_outcome_for_test(crate::detect::worker::Outcome {
        id,
        at: Instant::now(),
        mode: DetectMode::Motion,
        detections: Vec::new(),
        preview: None,
        scene_jump: false,
        story: Some(crate::story::tests::feed_of(&[
            crate::story::tests::person_at(0.2),
        ])),
    });

    assert!(
        delays
            .lock()
            .unwrap()
            .iter()
            .any(|delay| *delay <= Duration::from_millis(1)),
        "a queued story wakes the UI without waiting for another poll"
    );
    detect.shutdown();
}

#[test]
fn poll_installs_a_story_wakeup_for_later_worker_results() {
    let _turn = crate::story::tests::serial();
    let (mut state, id) = state_with(objects(), true);
    state.settings.detection.story_tracking = true;
    let mut detect = DetectUi::default();
    let device = state.settings.detection.device_for(false);
    detect.detector =
        Some(Detector::spawn(file_loader(device, None)).expect("detector worker starts"));
    detect.device = device;
    let ctx = egui::Context::default();
    let delays = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let recorded = std::sync::Arc::clone(&delays);
    ctx.set_request_repaint_callback(move |info| recorded.lock().unwrap().push(info.delay));
    detect.poll(&state, &ctx);
    delays.lock().unwrap().clear();

    detect.push_outcome_for_test(crate::detect::worker::Outcome {
        id,
        at: Instant::now(),
        mode: DetectMode::Objects,
        detections: Vec::new(),
        preview: None,
        scene_jump: false,
        story: Some(crate::story::tests::feed_of(&[
            crate::story::tests::person_at(0.2),
        ])),
    });

    assert!(
        delays
            .lock()
            .unwrap()
            .iter()
            .any(|delay| *delay <= Duration::from_millis(1))
    );
    detect.shutdown();
}

#[test]
fn poll_feeds_pending_story_at_worker_time_and_schedules_its_expiry() {
    let _turn = crate::story::tests::serial();
    let (mut state, id) = state_with(objects(), true);
    state.settings.detection.story_tracking = true;
    let mut detect = DetectUi::default();
    let device = state.settings.detection.device_for(false);
    detect.detector =
        Some(Detector::spawn(file_loader(device, None)).expect("detector worker starts"));
    detect.device = device;
    let ctx = egui::Context::default();

    let delays = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let recorded = std::sync::Arc::clone(&delays);
    ctx.set_request_repaint_callback(move |info| recorded.lock().unwrap().push(info.delay));
    detect.poll(&state, &ctx);
    delays.lock().unwrap().clear();

    let made_at = Instant::now() - camdeck_sitemap::RETENTION + Duration::from_secs(3);
    detect
        .detector
        .as_ref()
        .expect("poll starts the active detector")
        .push_outcome_for_test(crate::detect::worker::Outcome {
            id,
            at: made_at,
            mode: DetectMode::Objects,
            detections: Vec::new(),
            preview: None,
            scene_jump: false,
            story: Some(crate::story::tests::feed_of(&[
                crate::story::tests::person_at(0.2),
            ])),
        });
    let schedule_ctx = egui::Context::default();
    let scheduled = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let recorded = std::sync::Arc::clone(&scheduled);
    schedule_ctx
        .set_request_repaint_callback(move |info| recorded.lock().unwrap().push(info.delay));

    detect.poll(&state, &schedule_ctx);

    let delay = scheduled
        .lock()
        .unwrap()
        .iter()
        .copied()
        .find(|delay| *delay > Duration::from_millis(1))
        .expect("poll schedules the fed item's expiry");
    assert!(
        delay > Duration::from_millis(1) && delay <= Duration::from_secs(3),
        "worker timestamp determines the fed item's wake-up, not poll time: {delay:?}"
    );
    assert!(
        detect.story().camera_keys().next().is_some(),
        "poll feeds the queued story into the hub"
    );
    detect.shutdown();
}

#[test]
fn poll_drops_story_payloads_that_expired_before_the_poll() {
    let _turn = crate::story::tests::serial();
    let (mut state, id) = state_with(objects(), true);
    state.settings.detection.story_tracking = true;
    let mut detect = DetectUi::default();
    let device = state.settings.detection.device_for(false);
    detect.detector =
        Some(Detector::spawn(file_loader(device, None)).expect("detector worker starts"));
    detect.device = device;
    let expired_at = Instant::now() - camdeck_sitemap::RETENTION - Duration::from_secs(1);
    let feed = crate::story::tests::feed_of(&[crate::story::tests::person_at(0.2)]);
    for offset in [Duration::ZERO, Duration::from_millis(250)] {
        detect
            .detector
            .as_ref()
            .expect("detector worker is installed")
            .push_outcome_for_test(crate::detect::worker::Outcome {
                id: id.clone(),
                at: expired_at + offset,
                mode: DetectMode::Objects,
                detections: Vec::new(),
                preview: None,
                scene_jump: false,
                story: Some(feed.clone()),
            });
    }

    detect.poll(&state, &egui::Context::default());

    assert!(
        detect.story().learned_zone_count() == 0,
        "expired worker frames cannot teach an arrival zone"
    );
    detect.shutdown();
}

#[test]
fn poll_does_not_schedule_an_expiry_for_a_drained_rejected_story() {
    let _turn = crate::story::tests::serial();
    let (mut state, id) = state_with(objects(), true);
    state.settings.detection.story_tracking = true;
    let mut detect = DetectUi::default();
    let device = state.settings.detection.device_for(false);
    detect.detector =
        Some(Detector::spawn(file_loader(device, None)).expect("detector worker starts"));
    detect.device = device;
    detect.poll(&state, &egui::Context::default());
    let schedule_ctx = egui::Context::default();
    let delays = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let recorded = std::sync::Arc::clone(&delays);
    schedule_ctx
        .set_request_repaint_callback(move |info| recorded.lock().unwrap().push(info.delay));

    detect
        .detector
        .as_ref()
        .expect("poll starts the active detector")
        .push_outcome_for_test(crate::detect::worker::Outcome {
            id,
            at: Instant::now(),
            mode: DetectMode::Motion,
            detections: Vec::new(),
            preview: None,
            scene_jump: false,
            story: Some(crate::story::Feed::default()),
        });

    detect.poll(&state, &schedule_ctx);

    assert!(
        delays.lock().unwrap().is_empty(),
        "a drained outcome rejected by mode mismatch leaves no pending story wake"
    );
    detect.shutdown();
}

#[test]
fn poll_ticks_at_real_time_after_feeding_worker_outcomes() {
    let _turn = crate::story::tests::serial();
    let ids = [
        camdeck_core::ids::DeviceId::lan("frame"),
        camdeck_core::ids::DeviceId::lan("source"),
    ];
    let mut state = crate::story::tests::state_with(&ids, objects());
    state.settings.detection.story_tracking = true;
    let mut detect = DetectUi::default();
    let device = state.settings.detection.device_for(false);
    detect.detector =
        Some(Detector::spawn(file_loader(device, None)).expect("detector worker starts"));
    detect.device = device;
    let ctx = egui::Context::default();
    let delays = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let recorded = std::sync::Arc::clone(&delays);
    ctx.set_request_repaint_callback(move |info| recorded.lock().unwrap().push(info.delay));
    detect.poll(&state, &ctx);
    detect.story().follow_settings(&state);
    let outcome_at = Instant::now() - Duration::from_millis(250);
    let due_story = crate::story::tests::add_story(
        detect.story(),
        &state,
        &ids[1],
        outcome_at - camdeck_sitemap::RETENTION + Duration::from_millis(100),
    );
    let live_story = crate::story::tests::add_story(
        detect.story(),
        &state,
        &ids[1],
        outcome_at - Duration::from_secs(5),
    );
    detect.story().tick(&state, outcome_at);
    let elapsed_before = detect
        .story()
        .stories()
        .iter()
        .find(|story| story.id == live_story)
        .expect("the later story remains open")
        .elapsed_s;
    detect
        .detector
        .as_ref()
        .expect("detector worker is installed")
        .push_outcome_for_test(crate::detect::worker::Outcome {
            id: ids[0].clone(),
            at: outcome_at,
            mode: DetectMode::Objects,
            detections: Vec::new(),
            preview: None,
            scene_jump: false,
            story: Some(crate::story::Feed::default()),
        });
    delays.lock().unwrap().clear();
    let schedule_ctx = egui::Context::default();
    let scheduled = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let recorded = std::sync::Arc::clone(&scheduled);
    schedule_ctx
        .set_request_repaint_callback(move |info| recorded.lock().unwrap().push(info.delay));

    detect.poll(&state, &schedule_ctx);

    let now = Instant::now();
    assert!(
        detect
            .story()
            .stories()
            .iter()
            .all(|story| story.id != due_story),
        "the story due after the worker timestamp expires at poll time"
    );
    let elapsed_after = detect
        .story()
        .stories()
        .iter()
        .find(|story| story.id == live_story)
        .expect("the later story remains open")
        .elapsed_s;
    assert!(
        elapsed_after >= elapsed_before,
        "elapsed time never regresses"
    );
    let next = detect
        .story()
        .next_expiry(now)
        .expect("the later story still has a deadline");
    assert!(
        next > Duration::from_secs(500) && next <= camdeck_sitemap::RETENTION,
        "poll schedules the later story, not the already-due one: {next:?}"
    );
    assert!(
        scheduled
            .lock()
            .unwrap()
            .iter()
            .any(|delay| *delay > Duration::from_secs(500))
    );
    detect.shutdown();
}

#[test]
fn poll_does_not_rewind_hub_for_a_delayed_worker_outcome() {
    let _turn = crate::story::tests::serial();
    let (mut state, id) = state_with(objects(), true);
    state.settings.detection.story_tracking = true;
    let mut detect = DetectUi::default();
    let device = state.settings.detection.device_for(false);
    detect.detector =
        Some(Detector::spawn(file_loader(device, None)).expect("detector worker starts"));
    detect.device = device;
    let newest = Instant::now();
    detect
        .story()
        .feed(&state, &id, crate::story::Feed::default(), newest);
    detect
        .detector
        .as_ref()
        .expect("detector worker is installed")
        .push_outcome_for_test(crate::detect::worker::Outcome {
            id,
            at: newest - camdeck_sitemap::RETENTION + Duration::from_secs(3),
            mode: DetectMode::Objects,
            detections: Vec::new(),
            preview: None,
            scene_jump: false,
            story: Some(crate::story::tests::feed_of(&[
                crate::story::tests::person_at(0.2),
            ])),
        });

    detect.poll(&state, &egui::Context::default());

    let now = Instant::now();
    let delay = detect
        .story()
        .next_expiry(now)
        .expect("the newer camera record remains retained");
    assert!(
        delay > camdeck_sitemap::RETENTION - Duration::from_secs(1)
            && delay <= camdeck_sitemap::RETENTION,
        "an older result cannot rewind or extend the newer camera lifetime: {delay:?}"
    );
    assert!(
        detect.story().tracked_track_count() == 0,
        "an older frame is ignored instead of being restamped and fed"
    );
    detect.shutdown();
}

#[test]
fn tracking_off_then_on_drops_a_queued_story_payload_through_advance_story() {
    let _turn = crate::story::tests::serial();
    let (mut state, id) = state_with(objects(), true);
    state.settings.detection.story_tracking = true;
    let mut detect = DetectUi::default();
    let device = state.settings.detection.device_for(false);
    detect.detector =
        Some(Detector::spawn(file_loader(device, None)).expect("detector worker starts"));
    detect.device = device;
    detect
        .detector
        .as_ref()
        .unwrap()
        .push_outcome_for_test(crate::detect::worker::Outcome {
            id,
            at: Instant::now(),
            mode: DetectMode::Objects,
            detections: Vec::new(),
            preview: None,
            scene_jump: false,
            story: Some(crate::story::Feed::default()),
        });

    state.settings.detection.story_tracking = false;
    crate::ui::story_tick::advance_story(
        &state,
        &mut detect,
        &egui::Context::default(),
        Instant::now(),
    );
    state.settings.detection.story_tracking = true;
    detect.poll(&state, &egui::Context::default());

    assert!(detect.story().camera_keys().next().is_none());
    detect.shutdown();
}
