use std::time::{Duration, Instant};

use camdeck_sitemap::pose::PoseState;
use camdeck_sitemap::{StoryState, View, ViewKey};

use super::confidence::{ticks, transit, world};
use super::prediction_paths::{pose, set_pose};
use super::*;

type PoseInvalidation = (&'static str, fn(&mut camdeck_sitemap::pose::CameraPose));

fn on_prediction<R>(
    hub: &Hub,
    state: &AppState,
    now: Instant,
    placed: impl Fn(&CameraKey) -> bool,
    inspect: impl FnOnce(&crate::story::Prediction) -> R,
) -> R {
    match hub.prediction(state, now, placed) {
        crate::story::PredictionState::On(prediction) => inspect(&prediction),
        other => panic!("prediction should be on, got {other:?}"),
    }
}

fn expected_story(prediction: &crate::story::Prediction) -> &crate::story::StoryPrediction {
    prediction
        .stories
        .iter()
        .find(|story| matches!(story.state, StoryState::Expected { .. }))
        .expect("a trained exit has an expected story")
}

#[test]
fn prediction_chords_have_exact_endpoints_widths_and_learning_state() {
    let _turn = serial();
    let (state, ids, hub, now) = trained_open_story();
    let toward = key_of(&state, &ids[1]);
    let (story_id, from_point, to_point, widths, window) = on_prediction(
        &hub,
        &state,
        now,
        |_| true,
        |prediction| {
            let story = expected_story(prediction);
            let chip = camera_chip(story, &toward);
            let crate::story::Geometry::Chord(chord) = &chip.geometry else {
                panic!("ready route has a chord: {:?}", chip.geometry);
            };
            (
                story.id,
                chord.from,
                chord.to,
                chord.widths_m.expect("ready route has widths"),
                match story.state {
                    StoryState::Expected { window_s } => window_s,
                    _ => panic!("ready route has an expected state"),
                },
            )
        },
    );
    let story = hub
        .stories()
        .iter()
        .find(|story| story.id == story_id)
        .expect("the predicted story remains in the hub");
    let exit_zone = hub
        .engine()
        .exit_zone(story_id)
        .expect("the route has an exit zone");
    let entry_zone = story
        .candidates
        .iter()
        .find_map(|candidate| match candidate.node {
            camdeck_sitemap::Node::Zone(zone)
                if hub
                    .engine()
                    .zones()
                    .view_of(zone)
                    .is_some_and(|view| view.camera == toward) =>
            {
                Some(zone)
            }
            _ => None,
        })
        .expect("the route has a destination zone");
    let expected_from = expected_zone_site_point(&state, &hub, exit_zone);
    let expected_to = expected_zone_site_point(&state, &hub, entry_zone);
    for (got, expected) in [(from_point, expected_from), (to_point, expected_to)] {
        assert!(
            (got[0] - expected[0]).abs() < 1e-4,
            "{got:?} != {expected:?}"
        );
        assert!(
            (got[1] - expected[1]).abs() < 1e-4,
            "{got:?} != {expected:?}"
        );
    }
    let length = (from_point[0] - to_point[0]).hypot(from_point[1] - to_point[1]);
    let elapsed = hub
        .stories()
        .iter()
        .find(|story| story.from == key_of(&state, &ids[0]))
        .expect("trained story remains")
        .elapsed_s;
    let expected_end = (0.15 * length * (elapsed / window.1 as f32).min(1.0)).clamp(0.5, 5.0);
    assert!((widths.0 - 0.5).abs() < 1e-6);
    assert!((widths.1 - expected_end).abs() < 1e-5);

    let (mut learning_state, learning_ids) = world();
    let mut learning_hub = Hub::default();
    let mut learning_now = Instant::now();
    for _ in 0..19 {
        learning_now = transit(
            &mut learning_hub,
            &learning_state,
            &learning_ids,
            learning_now,
        );
    }
    learning_now = ticks(
        &mut learning_hub,
        &learning_state,
        &learning_ids,
        Some(0),
        8,
        learning_now,
    );
    learning_now = ticks(
        &mut learning_hub,
        &learning_state,
        &learning_ids,
        None,
        20,
        learning_now,
    );
    let learning_from = key_of(&learning_state, &learning_ids[0]);
    let learning_to = key_of(&learning_state, &learning_ids[1]);
    set_pose(
        &mut learning_state,
        &learning_from,
        View::Home,
        pose([10.0, 20.0], 0.0),
    );
    set_pose(
        &mut learning_state,
        &learning_to,
        View::Home,
        pose([20.0, 20.0], 0.0),
    );
    on_prediction(
        &learning_hub,
        &learning_state,
        learning_now,
        |_| true,
        |prediction| {
            let story = prediction
                .stories
                .iter()
                .find(|story| matches!(story.state, StoryState::Learning { .. }))
                .expect("nineteen transits remain learning");
            let chip = camera_chip(story, &learning_to);
            assert_eq!(chip.band, None);
            assert!(matches!(
                &chip.geometry,
                crate::story::Geometry::Chord(chord)
                    if chord.learning && chord.widths_m.is_none()
            ));
        },
    );
}

fn camera_chip<'a>(
    story: &'a crate::story::StoryPrediction,
    camera: &CameraKey,
) -> &'a crate::story::Chip {
    story
        .chips
        .iter()
        .find(|chip| {
            matches!(
                &chip.target,
                crate::story::Target::Camera { camera: target, view: View::Home } if target == camera
            )
        })
        .expect("camera route has a chip")
}

fn expected_zone_site_point(
    state: &AppState,
    hub: &Hub,
    zone: camdeck_sitemap::ZoneId,
) -> [f32; 2] {
    let view = hub
        .engine()
        .zones()
        .view_of(zone)
        .expect("the zone belongs to a camera view");
    let centre = hub
        .engine()
        .zones()
        .zones(view)
        .iter()
        .find(|candidate| candidate.id == zone)
        .expect("the view contains the zone")
        .centre;
    let pose_state = state.sitemap.poses.get(view).expect("the view has a pose");
    let pose = pose_state.pose().expect("the view pose is known");
    let ground = camdeck_sitemap::predict::ground_point(pose_state, [64.0, 64.0], centre)
        .expect("the zone centre projects onto the ground");
    let rotated = camdeck_geo::solve::rotate(
        [f64::from(ground[0]), f64::from(ground[1])],
        f64::from(pose.yaw_deg.value.to_radians()),
    );
    [
        pose.xy.value[0] + rotated[0] as f32,
        pose.xy.value[1] + rotated[1] as f32,
    ]
}

#[test]
fn zone_geometry_reports_each_failure_at_the_correct_endpoint() {
    let _turn = serial();
    let (state, ids, hub, now) = trained_open_story();
    let from = key_of(&state, &ids[0]);
    let toward = key_of(&state, &ids[1]);

    on_prediction(
        &hub,
        &state,
        now + Duration::from_secs(45),
        |camera| camera != &toward,
        |prediction| {
            assert!(matches!(
                camera_chip(expected_story(prediction), &toward).geometry,
                crate::story::Geometry::Tray { ref camera } if camera == &toward
            ));
        },
    );
    on_prediction(
        &hub,
        &state,
        now + Duration::from_secs(45),
        |camera| camera != &from,
        |prediction| {
            assert!(matches!(
                camera_chip(expected_story(prediction), &toward).geometry,
                crate::story::Geometry::AtDestination {
                    camera: ref destination,
                    reason: crate::story::GeometryReason::ExitUnplaced,
                    about: ref failed,
                } if destination == &toward && failed == &from
            ));
        },
    );
    on_prediction(
        &hub,
        &state,
        now + Duration::from_secs(45),
        |_| false,
        |prediction| {
            assert!(matches!(
                camera_chip(expected_story(prediction), &toward).geometry,
                crate::story::Geometry::Tray { ref camera } if camera == &toward
            ));
        },
    );

    for (failed_camera, about) in [(&toward, &toward), (&from, &from)] {
        let mut untrusted = state.clone();
        let mut bad_pose = pose(
            if failed_camera == &from {
                [0.0, 0.0]
            } else {
                [20.0, 0.0]
            },
            37.0,
        );
        bad_pose.yaw_deg.cov = 16.0f32.powi(2);
        set_pose(&mut untrusted, failed_camera, View::Home, bad_pose);
        on_prediction(
            &hub,
            &untrusted,
            now,
            |_| true,
            |prediction| {
                assert!(matches!(
                    camera_chip(expected_story(prediction), &toward).geometry,
                    crate::story::Geometry::AtDestination {
                        camera: ref destination,
                        reason: crate::story::GeometryReason::PoseUntrusted,
                        about: ref failed,
                    } if destination == &toward && failed == about
                ));
            },
        );
    }

    for failed_camera in [&toward, &from] {
        let invalid_states = [
            PoseState::Settling {
                since: now,
                expect: Some(View::Home),
            },
            PoseState::Unknown { since: now },
            PoseState::Known {
                view: View::Preset(1),
                pose: pose(
                    if failed_camera == &from {
                        [0.0, 0.0]
                    } else {
                        [20.0, 0.0]
                    },
                    37.0,
                ),
            },
        ];
        for invalid_pose in invalid_states {
            let mut untrusted = state.clone();
            untrusted.sitemap.poses.insert(
                ViewKey {
                    camera: failed_camera.clone(),
                    view: View::Home,
                },
                invalid_pose,
            );
            on_prediction(
                &hub,
                &untrusted,
                now,
                |_| true,
                |prediction| {
                    assert!(matches!(
                        camera_chip(expected_story(prediction), &toward).geometry,
                        crate::story::Geometry::AtDestination {
                            camera: ref destination,
                            reason: crate::story::GeometryReason::PoseUntrusted,
                            about: ref failed,
                        } if destination == &toward && failed == failed_camera
                    ));
                },
            );
        }
    }

    for failed_camera in [&toward, &from] {
        let mut no_picture = state.clone();
        let device = if failed_camera == &toward {
            ids[1].clone()
        } else {
            ids[0].clone()
        };
        no_picture.ptz_moves.insert(device, 1);
        on_prediction(
            &hub,
            &no_picture,
            now,
            |_| true,
            |prediction| {
                assert!(matches!(
                    camera_chip(expected_story(prediction), &toward).geometry,
                    crate::story::Geometry::AtDestination {
                        camera: ref destination,
                        reason: crate::story::GeometryReason::NoPicture,
                        about: ref failed,
                    } if destination == &toward && failed == failed_camera
                ));
            },
        );
    }
    let mut untrusted_without_picture = state.clone();
    untrusted_without_picture
        .ptz_moves
        .insert(ids[1].clone(), 1);
    let mut bad_destination_pose = pose([20.0, 0.0], 37.0);
    bad_destination_pose.yaw_deg.cov = 16.0f32.powi(2);
    set_pose(
        &mut untrusted_without_picture,
        &toward,
        View::Home,
        bad_destination_pose,
    );
    on_prediction(
        &hub,
        &untrusted_without_picture,
        now,
        |_| true,
        |prediction| {
            assert!(matches!(
                camera_chip(expected_story(prediction), &toward).geometry,
                crate::story::Geometry::AtDestination {
                    camera: ref destination,
                    reason: crate::story::GeometryReason::PoseUntrusted,
                    about: ref failed,
                } if destination == &toward && failed == &toward
            ));
        },
    );

    for failed_camera in [&toward, &from] {
        let mut out_of_range = state.clone();
        let mut bad_pose = pose(
            if failed_camera == &from {
                [0.0, 0.0]
            } else {
                [20.0, 0.0]
            },
            37.0,
        );
        bad_pose.tilt_deg.value = -29.5;
        bad_pose.tilt_deg.cov = 0.01;
        set_pose(&mut out_of_range, failed_camera, View::Home, bad_pose);
        on_prediction(
            &hub,
            &out_of_range,
            now,
            |_| true,
            |prediction| {
                assert!(matches!(
                    camera_chip(expected_story(prediction), &toward).geometry,
                    crate::story::Geometry::AtDestination {
                        camera: ref destination,
                        reason: crate::story::GeometryReason::ZoneOutOfRange,
                        about: ref failed,
                    } if destination == &toward && failed == failed_camera
                ));
            },
        );
    }
}

#[test]
fn invalid_projection_inputs_are_reported_as_untrusted_pose() {
    let _turn = serial();
    let (state, ids, hub, now) = trained_open_story();
    let destination = key_of(&state, &ids[1]);
    let invalidations: [PoseInvalidation; 11] = [
        ("zero hfov", |pose| pose.hfov_deg.value = 0.0),
        ("tiny hfov", |pose| pose.hfov_deg.value = f32::MIN_POSITIVE),
        ("zero height", |pose| pose.height_m.value = 0.0),
        ("negative height", |pose| pose.height_m.value = -1.0),
        ("negative height covariance", |pose| {
            pose.height_m.cov = -1.0
        }),
        ("NaN height covariance", |pose| pose.height_m.cov = f32::NAN),
        ("distortion past constructor limit", |pose| {
            pose.distortion[0] = 10.01
        }),
        ("tilt at 90", |pose| pose.tilt_deg.value = 90.0),
        ("tilt at -90", |pose| pose.tilt_deg.value = -90.0),
        ("tilt past 90", |pose| pose.tilt_deg.value = 90.001),
        ("NaN distortion", |pose| pose.distortion[0] = f32::NAN),
    ];

    for (case, invalidate) in invalidations {
        let mut invalid_state = state.clone();
        let mut invalid_pose = pose([20.0, 0.0], 37.0);
        invalidate(&mut invalid_pose);
        set_pose(&mut invalid_state, &destination, View::Home, invalid_pose);
        on_prediction(
            &hub,
            &invalid_state,
            now,
            |_| true,
            |prediction| {
                assert!(
                    matches!(
                        camera_chip(expected_story(prediction), &destination).geometry,
                        crate::story::Geometry::AtDestination {
                            ref camera,
                            reason: crate::story::GeometryReason::PoseUntrusted,
                            ref about,
                        } if camera == &destination && about == &destination
                    ),
                    "{case}"
                );
            },
        );
    }
}

#[test]
fn story_states_keep_only_their_allowed_chips_and_assessments() {
    let _turn = serial();
    let (state, _ids, mut hub, now) = trained_open_story();
    hub.tick(&state, now + Duration::from_secs(45));
    on_prediction(
        &hub,
        &state,
        now + Duration::from_secs(45),
        |_| true,
        |prediction| {
            let story = prediction
                .stories
                .iter()
                .find(|story| story.state == StoryState::Overdue)
                .expect("the expected route becomes overdue");
            assert!(!story.chips.is_empty(), "overdue keeps ranked targets");
            assert!(story.chips.iter().all(|chip| {
                chip.band.is_some()
                    && chip.assessment == crate::story::Assessment::NoWindow
                    && (!matches!(chip.target, crate::story::Target::Camera { .. })
                        || matches!(
                            chip.geometry,
                            crate::story::Geometry::Tray { .. }
                                | crate::story::Geometry::AtDestination {
                                    reason: crate::story::GeometryReason::Overdue,
                                    ..
                                }
                        ))
                    && !matches!(chip.assessment, crate::story::Assessment::Learning { .. })
            }));
            assert!(
                story.chips.iter().any(|chip| {
                    matches!(
                        chip.target,
                        crate::story::Target::LeftSite
                            | crate::story::Target::Indoors
                            | crate::story::Target::StandingStill
                    ) && chip.assessment == crate::story::Assessment::NoWindow
                        && chip.band.is_some()
                        && chip.geometry == crate::story::Geometry::None
                }),
                "sink targets keep bands but have no transit estimate"
            );
        },
    );

    let (arrived_state, arrived_ids) = world();
    let mut arrived_hub = Hub::default();
    let mut arrived_now = Instant::now();
    for _ in 0..20 {
        arrived_now = transit(&mut arrived_hub, &arrived_state, &arrived_ids, arrived_now);
    }
    arrived_now = ticks(
        &mut arrived_hub,
        &arrived_state,
        &arrived_ids,
        Some(0),
        8,
        arrived_now,
    );
    arrived_now = ticks(
        &mut arrived_hub,
        &arrived_state,
        &arrived_ids,
        None,
        20,
        arrived_now,
    );
    arrived_now = ticks(
        &mut arrived_hub,
        &arrived_state,
        &arrived_ids,
        Some(1),
        8,
        arrived_now,
    );
    arrived_hub.tick(&arrived_state, arrived_now);
    on_prediction(
        &arrived_hub,
        &arrived_state,
        arrived_now,
        |_| true,
        |prediction| {
            let story = prediction
                .stories
                .iter()
                .find(|story| story.state == StoryState::Arrived)
                .expect("re-entry links the story");
            assert!(story.chips.is_empty());
        },
    );

    let (mut paused_state, paused_ids, mut paused_hub, paused_now) = trained_open_story();
    paused_state.ptz_moves.insert(paused_ids[0].clone(), 1);
    paused_hub.feed(
        &paused_state,
        &paused_ids[0],
        Feed::default(),
        paused_now + Duration::from_millis(250),
    );
    on_prediction(
        &paused_hub,
        &paused_state,
        paused_now + Duration::from_millis(250),
        |_| true,
        |prediction| {
            let story = prediction
                .stories
                .iter()
                .find(|story| story.state == StoryState::Paused)
                .expect("moving the exit camera pauses its story");
            assert!(story.chips.is_empty());
        },
    );

    let (ended_state, _, mut ended_hub, ended_now) = trained_open_story();
    ended_hub.tick(&ended_state, ended_now + Duration::from_secs(601));
    assert!(
        ended_hub.stories().is_empty(),
        "the hub drops its one-pass Ended story"
    );
    on_prediction(
        &ended_hub,
        &ended_state,
        ended_now + Duration::from_secs(601),
        |_| true,
        |prediction| {
            assert!(
                prediction.stories.is_empty(),
                "ended stories are not retained by the hub or prediction view"
            );
        },
    );
}

#[test]
fn off_and_tracking_off_are_distinct_with_tracking_enabled_in_off_state() {
    let _turn = serial();
    let (mut state, _) = world();
    let hub = Hub::default();
    state.settings.detection.story_tracking = true;
    state.settings.map.prediction = false;
    assert!(matches!(
        hub.prediction(&state, Instant::now(), |_| true),
        crate::story::PredictionState::Off
    ));

    state.settings.map.prediction = true;
    state.settings.detection.story_tracking = false;
    assert!(matches!(
        hub.prediction(&state, Instant::now(), |_| true),
        crate::story::PredictionState::TrackingOff
    ));
}
