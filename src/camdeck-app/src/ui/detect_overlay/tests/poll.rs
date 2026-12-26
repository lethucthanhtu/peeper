use std::time::{Duration, Instant};

use super::*;
use crate::detect::worker::{Detector, file_loader};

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
            story: Some(crate::story::Feed::default()),
        });

    let delays = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let recorded = std::sync::Arc::clone(&delays);
    ctx.set_request_repaint_callback(move |info| recorded.lock().unwrap().push(info.delay));
    crate::ui::story_tick::advance_story(&state, &mut detect, &ctx, Instant::now());
    let pending_delay = delays
        .lock()
        .unwrap()
        .first()
        .copied()
        .expect("advance_story schedules the pending outcome before poll drains it");
    assert!(
        pending_delay > Duration::from_millis(1) && pending_delay <= Duration::from_secs(3),
        "pending outcome expiry is an independent wake-up: {pending_delay:?}"
    );

    detect.poll(&state, &ctx);

    let delay = *delays
        .lock()
        .unwrap()
        .last()
        .expect("poll scheduled the fed item");
    assert!(
        delay > Duration::from_millis(1) && delay <= Duration::from_secs(3),
        "worker timestamp determines the fed item's wake-up, not poll time: {delay:?}"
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
            story: Some(crate::story::Feed::default()),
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
    detect.shutdown();
}
