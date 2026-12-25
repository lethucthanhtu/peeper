use std::time::{Duration, Instant};

use camdeck_geo::{Estimate, Source};
use camdeck_sitemap::{Class, Det, Tracker};

use super::*;

fn estimate(value: f32) -> Estimate<f32> {
    Estimate {
        value,
        cov: (value.abs() * 0.05).powi(2),
        source: Source::OwnerSet,
    }
}

fn pose() -> CameraPose {
    CameraPose {
        xy: Estimate {
            value: [10.0, 20.0],
            cov: [[0.0; 2]; 2],
            source: Source::OwnerSet,
        },
        height_m: estimate(3.0),
        yaw_deg: estimate(90.0),
        tilt_deg: estimate(45.0),
        hfov_deg: estimate(90.0),
        distortion: [0.0, 0.0],
        reach_set_m: None,
    }
}

fn known(view: View, pose: CameraPose) -> PoseState {
    PoseState::Known { view, pose }
}

fn tracker_at(foot: [f32; 2]) -> Tracker {
    let mut tracker = Tracker::new();
    let det = Det {
        rect: [foot[0] - 0.03, foot[1] - 0.1, foot[0] + 0.03, foot[1]],
        class: Class::Person,
        score: 0.9,
    };
    let now = Instant::now();
    tracker.update(&[det], now);
    tracker.update(&[det], now + Duration::from_millis(500));
    tracker
}

fn pose_map(
    camera: &CameraKey,
    view: View,
    pose: PoseState,
) -> std::collections::BTreeMap<ViewKey, PoseState> {
    [(
        ViewKey {
            camera: camera.clone(),
            view,
        },
        pose,
    )]
    .into()
}

fn paths(
    tracker: &Tracker,
    view: Option<View>,
    image_px: Option<[f32; 2]>,
    degraded: bool,
    poses: &std::collections::BTreeMap<ViewKey, PoseState>,
    is_placed: bool,
) -> Vec<TrackPath> {
    let key = CameraKey("gate".into());
    let camera = PredictionCamera {
        key: &key,
        tracker,
        view,
        image_px,
        degraded,
        fresh: true,
    };
    paths::track_paths(&camera, poses, &|_, _| is_placed)
}

#[test]
fn a_turned_camera_places_the_path_on_the_right_side_in_site_metres() {
    let key = CameraKey("gate".into());
    let pose = pose();
    let poses = pose_map(&key, View::Home, known(View::Home, pose));
    let track = tracker_at([0.75, 0.5]);
    let output = paths(
        &track,
        Some(View::Home),
        Some([1000.0, 1000.0]),
        false,
        &poses,
        true,
    );
    assert_eq!(output.len(), 1);

    // The camera-frame foot is (2.1213, 3.0). A clockwise 90-degree turn maps it to
    // (3.0, -2.1213); adding camera position (10, 20) gives (13, 17.8787).
    let point = output[0].start;
    assert!((point[0] - 13.0).abs() < 0.01, "{point:?}");
    assert!((point[1] - 17.8787).abs() < 0.01, "{point:?}");
    assert_eq!(output[0].points.len(), 4);
    for point in output[0].points {
        assert!((point[0] - 13.0).abs() < 0.01, "{point:?}");
        assert!((point[1] - 17.8787).abs() < 0.01, "{point:?}");
    }
}

#[test]
fn every_untrusted_or_missing_live_path_input_abstains() {
    let key = CameraKey("gate".into());
    let tracker = tracker_at([0.75, 0.5]);
    let good = pose_map(&key, View::Home, known(View::Home, pose()));
    assert_eq!(
        paths(
            &tracker,
            Some(View::Home),
            Some([1000.0, 1000.0]),
            false,
            &good,
            true
        )
        .len(),
        1
    );
    assert!(paths(&tracker, None, Some([1000.0, 1000.0]), false, &good, true).is_empty());
    assert!(paths(&tracker, Some(View::Home), None, false, &good, true).is_empty());
    assert!(
        paths(
            &tracker,
            Some(View::Home),
            Some([1000.0, 1000.0]),
            true,
            &good,
            true
        )
        .is_empty()
    );
    assert!(
        paths(
            &tracker,
            Some(View::Home),
            Some([1000.0, 1000.0]),
            false,
            &good,
            false
        )
        .is_empty()
    );
    assert!(
        paths(
            &tracker,
            Some(View::Home),
            Some([1000.0, 1000.0]),
            false,
            &std::collections::BTreeMap::new(),
            true
        )
        .is_empty()
    );

    let mut missing_position = pose();
    missing_position.xy.value[0] = f32::NAN;
    let bad_position = pose_map(&key, View::Home, known(View::Home, missing_position));
    assert!(
        paths(
            &tracker,
            Some(View::Home),
            Some([1000.0, 1000.0]),
            false,
            &bad_position,
            true
        )
        .is_empty()
    );

    let mut low_yaw = pose();
    low_yaw.yaw_deg.cov = (low_yaw.yaw_deg.value * 0.31).powi(2);
    let bad_yaw = pose_map(&key, View::Home, known(View::Home, low_yaw));
    assert!(
        paths(
            &tracker,
            Some(View::Home),
            Some([1000.0, 1000.0]),
            false,
            &bad_yaw,
            true
        )
        .is_empty()
    );

    let mut low_lens = pose();
    low_lens.tilt_deg.cov = (low_lens.tilt_deg.value * 0.35).powi(2);
    let bad_lens = pose_map(&key, View::Home, known(View::Home, low_lens));
    assert!(
        paths(
            &tracker,
            Some(View::Home),
            Some([1000.0, 1000.0]),
            false,
            &bad_lens,
            true
        )
        .is_empty()
    );

    let horizon = tracker_at([0.5, 0.01]);
    assert!(
        paths(
            &horizon,
            Some(View::Home),
            Some([1000.0, 1000.0]),
            false,
            &good,
            true
        )
        .is_empty()
    );

    let wrong_view = pose_map(&key, View::Home, known(View::Preset(3), pose()));
    assert!(
        paths(
            &tracker,
            Some(View::Home),
            Some([1000.0, 1000.0]),
            false,
            &wrong_view,
            true
        )
        .is_empty()
    );
}

#[test]
fn a_non_square_picture_uses_its_true_proportions() {
    let key = CameraKey("gate".into());
    let poses = pose_map(&key, View::Home, known(View::Home, pose()));
    let tracker = tracker_at([0.75, 0.55]);
    let square = paths(
        &tracker,
        Some(View::Home),
        Some([1000.0, 1000.0]),
        false,
        &poses,
        true,
    );
    let wide = paths(
        &tracker,
        Some(View::Home),
        Some([1920.0, 1080.0]),
        false,
        &poses,
        true,
    );
    assert_eq!(square.len(), 1);
    assert_eq!(wide.len(), 1);
    assert_ne!(square[0].start, wide[0].start);
}
