use std::time::{Duration, Instant};

use camdeck_geo::{Estimate, Source};
use camdeck_sitemap::pose::{CameraPose, PoseState};
use camdeck_sitemap::{TrackMotion, View, ViewKey};

use super::confidence::{ticks, transit, world, world_three};
use super::*;
use crate::story::{Geometry, GeometryReason, PredictionState};

fn estimate(value: f32) -> Estimate<f32> {
    Estimate {
        value,
        cov: (value.abs() * 0.05).powi(2),
        source: Source::OwnerSet,
    }
}

pub(super) fn pose(xy: [f32; 2], yaw_deg: f32) -> CameraPose {
    CameraPose {
        xy: Estimate {
            value: xy,
            cov: [[0.0; 2]; 2],
            source: Source::OwnerSet,
        },
        height_m: estimate(3.0),
        yaw_deg: estimate(yaw_deg),
        tilt_deg: estimate(45.0),
        hfov_deg: estimate(90.0),
        distortion: [0.0, 0.0],
        reach_set_m: None,
    }
}

pub(super) fn set_pose(state: &mut AppState, key: &CameraKey, view: View, pose: CameraPose) {
    state.sitemap.poses.insert(
        ViewKey {
            camera: key.clone(),
            view,
        },
        PoseState::Known { view, pose },
    );
}

pub(super) fn with_prediction<R>(
    hub: &Hub,
    state: &AppState,
    now: Instant,
    f: impl FnOnce(&crate::story::Prediction) -> R,
) -> R {
    match hub.prediction(state, now, |_| true) {
        PredictionState::On(model) => f(&model),
        other => panic!("prediction should be on, got {other:?}"),
    }
}

#[test]
fn hub_prediction_projects_moving_people_and_mirrors_yaw() {
    let _turn = serial();
    let (mut state, ids) = world_three();
    let gate = key_of(&state, &ids[0]);
    let yard = key_of(&state, &ids[1]);
    let side = key_of(&state, &ids[2]);
    let now = Instant::now();
    let mut hub = Hub::default();
    set_pose(&mut state, &gate, View::Home, pose([10.0, 20.0], 0.0));
    set_pose(&mut state, &yard, View::Home, pose([10.0, 20.0], 180.0));
    set_pose(&mut state, &side, View::Home, pose([10.0, 20.0], 90.0));
    let mut t = now;
    for i in 0..4 {
        let x = 0.1 + i as f32 * 0.1;
        hub.feed(&state, &ids[0], feed_of(&[person_at(x)]), t);
        hub.feed(&state, &ids[1], feed_of(&[]), t);
        hub.feed(
            &state,
            &ids[2],
            feed_of(&[Detection {
                class: DetClass::Vehicle,
                ..person_at(x)
            }]),
            t,
        );
        t += Duration::from_millis(500);
    }
    let (start, output) = with_prediction(&hub, &state, t, |model| {
        model
            .paths
            .iter()
            .find(|path| path.camera == gate)
            .map(|path| (path.start, path.points))
    })
    .expect("a live person produces a path");
    assert_eq!(output.len(), 4);
    let pose_state = state
        .sitemap
        .poses
        .get(&ViewKey {
            camera: gate.clone(),
            view: View::Home,
        })
        .unwrap();
    let expected_start =
        camdeck_sitemap::predict::ground_point(pose_state, [SIDE as f32; 2], [0.45, 0.8])
            .map(|point| [10.0 + point[0], 20.0 + point[1]])
            .expect("the tracked foot projects to the ground");
    assert!((start[0] - expected_start[0]).abs() < 0.01);
    assert!((start[1] - expected_start[1]).abs() < 0.01);
    let camera_path = camdeck_sitemap::predict::ground_path(
        &camdeck_sitemap::predict::camera_for_prediction(pose_state, [SIDE as f32; 2]).unwrap(),
        [SIDE as f32; 2],
        &TrackMotion {
            foot: [0.45, 0.8],
            velocity: [0.2, 0.0],
            over_s: 1.5,
        },
    )
    .unwrap();
    let expected = camera_path.map(|point| [10.0 + point[0], 20.0 + point[1]]);
    for (got, want) in output.into_iter().zip(expected) {
        assert!((got[0] - want[0]).abs() < 0.01, "{got:?} != {want:?}");
        assert!((got[1] - want[1]).abs() < 0.01, "{got:?} != {want:?}");
    }

    let mut mirrored_state = state.clone();
    set_pose(
        &mut mirrored_state,
        &gate,
        View::Home,
        pose([10.0, 20.0], 180.0),
    );
    let (mirrored_start, mirrored) = with_prediction(&hub, &mirrored_state, t, |model| {
        model
            .paths
            .iter()
            .find(|path| path.camera == gate)
            .map(|path| (path.start, path.points))
    })
    .expect("the mirrored pose still produces a path");
    assert!((mirrored_start[0] - (20.0 - expected_start[0])).abs() < 0.01);
    assert!((mirrored_start[1] - (40.0 - expected_start[1])).abs() < 0.01);
    let expected_mirror = camera_path.map(|point| [10.0 - point[0], 20.0 - point[1]]);
    for (got, want) in mirrored.into_iter().zip(expected_mirror) {
        assert!((got[0] - want[0]).abs() < 0.01, "{got:?} != {want:?}");
        assert!((got[1] - want[1]).abs() < 0.01, "{got:?} != {want:?}");
    }
    with_prediction(&hub, &state, t, |model| {
        assert!(
            model.paths.iter().all(|path| path.camera != side),
            "a non-person detection must not produce a prediction path"
        );
    });
}

#[test]
fn hub_prediction_ages_paths_but_keeps_a_trained_chord() {
    let _turn = serial();
    let (mut state, ids) = world();
    let mut hub = Hub::default();
    let mut t = Instant::now();
    for _ in 0..20 {
        t = transit(&mut hub, &state, &ids, t);
    }
    t = ticks(&mut hub, &state, &ids, Some(0), 8, t);
    t = ticks(&mut hub, &state, &ids, None, 20, t);
    hub.tick(&state, t + Duration::from_secs(1));

    let from = key_of(&state, &ids[0]);
    let toward = key_of(&state, &ids[1]);
    set_pose(&mut state, &from, View::Home, pose([10.0, 20.0], 0.0));
    set_pose(&mut state, &toward, View::Home, pose([20.0, 20.0], 0.0));
    for i in 0..4 {
        hub.feed(
            &state,
            &ids[0],
            feed_of(&[person_at(0.1 + i as f32 * 0.1)]),
            t,
        );
        hub.feed(&state, &ids[1], feed_of(&[]), t);
        t += Duration::from_millis(500);
    }
    let last_feed = t;

    with_prediction(&hub, &state, last_feed + Duration::from_secs(2), |model| {
        assert!(
            model.paths.iter().any(|path| path.camera == from),
            "the live track is present at two seconds"
        );
        assert!(model.stories.iter().any(|story| {
            story
                .chips
                .iter()
                .any(|chip| matches!(chip.geometry, Geometry::Chord(_)))
        }));
    });
    with_prediction(&hub, &state, last_feed + Duration::from_secs(4), |model| {
        assert!(
            model.paths.iter().all(|path| path.camera != from),
            "the path expires at four seconds"
        );
        assert!(model.stories.iter().any(|story| {
            story
                .chips
                .iter()
                .any(|chip| matches!(chip.geometry, Geometry::Chord(_)))
        }));
    });
}

#[test]
fn hub_prediction_keeps_chords_without_size_and_invalidates_them_on_view_change() {
    let _turn = serial();
    let (mut state, ids) = world();
    let mut hub = Hub::default();
    let mut now = Instant::now();
    for _ in 0..20 {
        now = transit(&mut hub, &state, &ids, now);
    }
    now = ticks(&mut hub, &state, &ids, Some(0), 8, now);
    now = ticks(&mut hub, &state, &ids, None, 20, now);
    hub.tick(&state, now + Duration::from_secs(1));
    let from = key_of(&state, &ids[0]);
    let toward = key_of(&state, &ids[1]);
    set_pose(&mut state, &from, View::Home, pose([10.0, 20.0], 90.0));
    set_pose(&mut state, &toward, View::Home, pose([10.0, 20.0], 90.0));

    with_prediction(&hub, &state, now, |model| {
        assert!(
            model
                .stories
                .iter()
                .flat_map(|s| &s.chips)
                .any(|chip| matches!(chip.geometry, Geometry::Chord(_)))
        );
    });
    hub.feed(
        &state,
        &ids[1],
        Feed::default(),
        now + Duration::from_millis(250),
    );
    with_prediction(&hub, &state, now + Duration::from_millis(250), |model| {
        assert!(
            model
                .stories
                .iter()
                .flat_map(|s| &s.chips)
                .any(|chip| matches!(chip.geometry, Geometry::Chord(_))),
            "a feed without image dimensions preserves the last matching size"
        );
    });

    set_pose(
        &mut state,
        &toward,
        View::Preset(3),
        pose([10.0, 20.0], 90.0),
    );
    state
        .active_preset
        .insert(ids[1].clone(), camdeck_core::ids::PresetId::new("3"));
    hub.feed(
        &state,
        &ids[1],
        Feed::default(),
        now + Duration::from_millis(500),
    );
    with_prediction(&hub, &state, now + Duration::from_millis(500), |model| {
        assert!(
            model
                .stories
                .iter()
                .flat_map(|s| &s.chips)
                .any(|chip| matches!(
                &chip.geometry,
                    Geometry::AtDestination {
                    camera,
                        reason: GeometryReason::NoPicture,
                        ..
                    } if *camera == toward
                )),
            "changing view invalidates the previous view picture size"
        );
    });
}

#[test]
fn hub_prediction_drops_removed_cameras_and_tracking_off_clears_picture_size() {
    let _turn = serial();
    let (mut state, ids) = world();
    let mut hub = Hub::default();
    let now = Instant::now();
    hub.feed(&state, &ids[0], feed_of(&[]), now);
    hub.feed(&state, &ids[1], feed_of(&[]), now);
    assert_eq!(hub.camera_keys().count(), 2);
    assert_eq!(
        hub.prediction_cameras(&state, now)
            .find(|camera| camera.key == &key_of(&state, &ids[0]))
            .and_then(|camera| camera.image_px),
        Some([SIDE as f32, SIDE as f32])
    );
    state.cameras.retain(|camera| camera.id != ids[1]);
    hub.tick(&state, now + Duration::from_millis(250));
    assert_eq!(hub.camera_keys().count(), 1);
    assert_eq!(
        hub.prediction_cameras(&state, now + Duration::from_millis(250))
            .count(),
        1
    );

    state.settings.detection.story_tracking = false;
    assert!(matches!(
        hub.prediction(&state, now + Duration::from_millis(500), |_| true),
        PredictionState::TrackingOff
    ));
    assert!(!hub.follow_settings(&state));
    assert_eq!(hub.camera_keys().count(), 0);
    assert!(
        hub.prediction_cameras(&state, now + Duration::from_secs(1))
            .next()
            .is_none()
    );
}
