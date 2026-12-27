use super::*;

#[test]
fn a_grid_frame_offer_installs_its_story_wakeup_before_submission() {
    let (mut st, watched, _) = eco_state();
    st.settings.eco = false;
    st.settings.detection.story_tracking = true;
    let tiles = Rec {
        frames: true,
        ..Rec::default()
    };
    let mut mem = GridMemory::default();
    let ctx = egui::Context::default();
    let delays = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let recorded = std::sync::Arc::clone(&delays);
    ctx.set_request_repaint_callback(move |info| recorded.lock().unwrap().push(info.delay));

    feed_detection(&st, &tiles, &mut mem, &watched, &ctx);
    mem.detect
        .push_outcome_for_test(crate::detect::worker::Outcome {
            id: watched,
            at: Instant::now(),
            mode: camdeck_config::model::DetectMode::Objects,
            detections: Vec::new(),
            preview: None,
            scene_jump: false,
            story: Some(crate::story::Feed::default()),
        });

    assert!(
        delays
            .lock()
            .unwrap()
            .iter()
            .any(|delay| *delay <= Duration::from_millis(1)),
        "queued story data wakes the UI without another frame or poll"
    );
    mem.detect.shutdown();
}

#[test]
fn offer_detection_frame_wakes_when_the_worker_queues_story_data() {
    let (mut st, watched, _) = eco_state();
    st.settings.eco = false;
    st.settings.detection.story_tracking = true;
    st.settings.detection.set_camera(
        &watched,
        camdeck_config::model::CameraDetection {
            mode: camdeck_config::model::DetectMode::Motion,
            ..camdeck_config::model::CameraDetection::default()
        },
    );
    let tiles = Rec {
        frames: true,
        ..Rec::default()
    };
    let mut mem = GridMemory::default();
    let ctx = egui::Context::default();
    let delays = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let recorded = std::sync::Arc::clone(&delays);
    ctx.set_request_repaint_callback(move |info| recorded.lock().unwrap().push(info.delay));

    let frame = tiles
        .take_frame(&watched)
        .expect("fixture provides a frame");
    offer_detection_frame(&st, &mut mem, &watched, frame, &ctx);
    camdeck_core::test_support::wait_until(
        "the worker did not wake after the direct grid offer",
        std::time::Duration::from_secs(5),
        std::time::Duration::from_millis(5),
        || {
            delays
                .lock()
                .unwrap()
                .iter()
                .any(|delay| *delay <= std::time::Duration::from_millis(1))
        },
    );

    mem.detect.shutdown();
}
