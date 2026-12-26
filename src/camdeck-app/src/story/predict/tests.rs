use std::collections::HashSet;
use std::time::Instant;

use camdeck_geo::Estimate;
use camdeck_geo::estimate::Source;
use camdeck_sitemap::pose::CameraPose;
use camdeck_sitemap::{Class, Node, Story, StoryId, StoryState, View, ZoneId};

use super::super::*;
use super::*;

#[test]
fn sink_chips_do_not_borrow_a_camera_pairs_estimate() {
    let candidates = vec![camdeck_sitemap::story::RankedNode {
        node: Node::LeftSite,
        share: 0.6,
        band: Likelihood::Likely,
    }];
    let story = Story {
        id: StoryId::new(4),
        class: Class::Person,
        linked: false,
        from: CameraKey("gate".into()),
        toward: Some(CameraKey("yard".into())),
        state: StoryState::Expected { window_s: (8, 15) },
        elapsed_s: 5.0,
        top: candidates.clone(),
        candidates,
    };
    assert_eq!(
        chips::assessment(
            &story,
            Node::LeftSite,
            Some(ZoneId(1)),
            &Hub::default(),
            0.6
        ),
        Assessment::NoWindow
    );
}

#[test]
fn exit_stage_failure_precedes_a_later_destination_failure() {
    assert_eq!(
        select_failure(ZoneFailure::PoseUntrusted, ZoneFailure::ExitUnplaced),
        (Endpoint::Exit, ZoneFailure::ExitUnplaced)
    );
    assert_eq!(
        select_failure(ZoneFailure::PoseUntrusted, ZoneFailure::PoseUntrusted),
        (Endpoint::Destination, ZoneFailure::PoseUntrusted)
    );
}

#[test]
fn untrusted_projection_pose_is_rejected_before_image_lookup() {
    let estimate = |value| Estimate {
        value,
        cov: 0.0,
        source: Source::OwnerSet,
    };
    let pose = CameraPose {
        xy: Estimate {
            value: [0.0, 0.0],
            cov: [[0.0; 2]; 2],
            source: Source::OwnerSet,
        },
        height_m: estimate(3.0),
        yaw_deg: estimate(0.0),
        tilt_deg: Estimate {
            value: 45.0,
            cov: 16.0f32.powi(2),
            source: Source::OwnerSet,
        },
        hfov_deg: estimate(90.0),
        distortion: [0.0, 0.0],
        reach_set_m: None,
    };

    assert!(!geometry::trusted_projection_pose(&pose));
}

#[test]
fn a_zero_width_window_keeps_exact_finite_chord_widths() {
    let widths = geometry::chord_widths([0.0, 0.0], [20.0, 0.0], (0, 0), 0.0);

    assert_eq!(widths, (0.5, 3.0));
    assert!(widths.0.is_finite() && widths.1.is_finite());
}

#[test]
fn each_chip_window_sets_its_own_chord_width() {
    let from: [f32; 2] = [0.0, 0.0];
    let to: [f32; 2] = [20.0, 0.0];
    let elapsed_s = 5.0;
    let first = geometry::chord_widths(from, to, (1, 10), elapsed_s);
    let second = geometry::chord_widths(from, to, (1, 20), elapsed_s);

    let length = (to[0] - from[0]).hypot(to[1] - from[1]);
    let expected_first = 0.15 * length * (elapsed_s / 10.0);
    let expected_second = 0.15 * length * (elapsed_s / 20.0);
    assert_eq!(first, (0.5, expected_first));
    assert_eq!(second, (0.5, expected_second));
    assert_ne!(first, second);
}

#[test]
fn chips_keep_share_order_and_never_exceed_three() {
    let candidates: Vec<_> = [
        Node::LeftSite,
        Node::Indoors,
        Node::StandingStill,
        Node::BlindSpot(7),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, node)| camdeck_sitemap::story::RankedNode {
        node,
        share: [0.1, 0.9, 0.8, 0.7][i],
        band: if i == 0 {
            Likelihood::Possible
        } else {
            Likelihood::Likely
        },
    })
    .collect();
    let story = Story {
        id: StoryId::new(4),
        class: Class::Person,
        linked: false,
        from: CameraKey("gate".into()),
        toward: None,
        state: StoryState::Expected { window_s: (8, 15) },
        elapsed_s: 5.0,
        top: candidates.clone(),
        candidates,
    };
    let chips =
        chips::story_prediction(&story, &Hub::default(), &[], &Default::default(), &|_| true).chips;
    assert_eq!(chips.len(), 3);
    assert_eq!(
        chips
            .iter()
            .map(|chip| chip.target.clone())
            .collect::<Vec<_>>(),
        [
            Target::Indoors,
            Target::StandingStill,
            Target::BlindSpot {
                id: 7,
                near: CameraKey("gate".into()),
            },
        ]
    );
}

#[test]
fn unresolved_first_candidate_does_not_consume_a_story_chip_slot() {
    let candidates = vec![
        camdeck_sitemap::story::RankedNode {
            node: Node::Zone(ZoneId(999_999)),
            share: 0.9,
            band: Likelihood::Likely,
        },
        camdeck_sitemap::story::RankedNode {
            node: Node::LeftSite,
            share: 0.4,
            band: Likelihood::Possible,
        },
        camdeck_sitemap::story::RankedNode {
            node: Node::Indoors,
            share: 0.3,
            band: Likelihood::Possible,
        },
        camdeck_sitemap::story::RankedNode {
            node: Node::StandingStill,
            share: 0.2,
            band: Likelihood::Possible,
        },
    ];
    let story = Story {
        id: StoryId::new(4),
        class: Class::Person,
        linked: false,
        from: CameraKey("gate".into()),
        toward: None,
        state: StoryState::Expected { window_s: (8, 15) },
        elapsed_s: 5.0,
        top: candidates.clone(),
        candidates,
    };
    let chips =
        chips::story_prediction(&story, &Hub::default(), &[], &Default::default(), &|_| true).chips;
    assert_eq!(chips.len(), 3);
    assert_eq!(
        chips
            .iter()
            .map(|chip| chip.target.clone())
            .collect::<Vec<_>>(),
        [Target::LeftSite, Target::Indoors, Target::StandingStill]
    );
}

#[test]
fn terminal_story_states_have_no_chips_at_the_story_prediction_boundary() {
    let _turn = crate::story::tests::serial();
    let (state, _, hub, _) = crate::story::tests::trained_open_story();
    let expected = hub
        .stories()
        .iter()
        .find(|story| matches!(story.state, StoryState::Expected { .. }))
        .expect("training leaves an expected story");
    let prediction = |story: &Story| {
        chips::story_prediction(story, &hub, &[], &state.sitemap.poses, &|_| true).chips
    };

    assert!(!prediction(expected).is_empty());
    for state in [StoryState::Arrived, StoryState::Paused, StoryState::Ended] {
        let terminal = Story {
            state,
            ..expected.clone()
        };
        assert!(
            prediction(&terminal).is_empty(),
            "{state:?} story must not expose chips"
        );
    }
}

#[test]
fn learning_candidates_sort_by_count_then_zone_and_fill_only_open_slots() {
    let routes = vec![(ZoneId(4), 7, 20), (ZoneId(2), 7, 20), (ZoneId(3), 9, 20)];
    assert!(
        chips::select_learning_routes(1, routes.clone(), &HashSet::new(), &Hub::default())
            .is_empty()
    );
    assert!(chips::select_learning_routes(3, routes, &HashSet::new(), &Hub::default()).is_empty());
}

#[test]
fn path_and_chord_debug_output_never_contains_coordinates() {
    let path = TrackPath {
        camera: CameraKey("gate".into()),
        view: View::Home,
        start: [9876.5, -9876.5],
        points: [[9876.5, -9876.5]; 4],
    };
    let chord = Chord {
        from: [9876.5, -9876.5],
        to: [12345.75, -12345.75],
        learning: false,
        widths_m: Some((0.5, 1.0)),
    };
    let debug = format!("{path:?} {chord:?}");
    assert!(!debug.contains("9876.5") && !debug.contains("12345.75"));
    assert!(debug.contains("points: 5") && debug.contains("points: 2"));
}

#[test]
fn prediction_off_and_tracking_off_are_distinct_states() {
    let dir = crate::test_home::data_dir();
    let mut state = AppState::new(
        &dir,
        &camdeck_config::model::Config::default(),
        camdeck_config::model::Layout::default(),
    );
    let hub = Hub::default();
    state.settings.detection.story_tracking = true;
    state.settings.map.prediction = false;
    assert!(matches!(
        hub.prediction(&state, Instant::now(), |_| true),
        PredictionState::Off
    ));
    state.settings.map.prediction = true;
    state.settings.detection.story_tracking = false;
    assert!(matches!(
        hub.prediction(&state, Instant::now(), |_| true),
        PredictionState::TrackingOff
    ));
    state.settings.map.prediction = false;
    assert!(matches!(
        hub.prediction(&state, Instant::now(), |_| true),
        PredictionState::TrackingOff
    ));
}

#[test]
fn overdue_camera_candidates_have_exact_geometry_with_and_without_an_exit_zone() {
    let _turn = crate::story::tests::serial();
    let (state, _, hub, _) = crate::story::tests::trained_open_story();
    let expected = hub
        .stories()
        .iter()
        .find(|story| matches!(story.state, StoryState::Expected { .. }))
        .expect("training leaves an expected story");
    let destination = expected
        .candidates
        .iter()
        .find_map(|candidate| match candidate.node {
            Node::Zone(zone) => hub.engine().zones().view_of(zone),
            _ => None,
        })
        .expect("the story has a camera destination")
        .camera
        .clone();

    for (has_exit, is_placed) in [(true, true), (true, false), (false, true), (false, false)] {
        let mut story = expected.clone();
        story.state = StoryState::Overdue;
        story.candidates.retain(|candidate| {
            matches!(
                candidate.node,
                Node::Zone(zone)
                    if hub.engine().zones().view_of(zone).is_some_and(|view| view.camera == destination)
            )
        });
        story.candidates.push(camdeck_sitemap::story::RankedNode {
            node: Node::LeftSite,
            share: 0.1,
            band: Likelihood::Possible,
        });
        if !has_exit {
            story.id = StoryId::new(u64::MAX);
        }
        let prediction =
            chips::story_prediction(&story, &hub, &[], &state.sitemap.poses, &|camera| {
                is_placed && camera == &destination
            });
        let chip = prediction
            .chips
            .iter()
            .find(|chip| {
                matches!(
                    &chip.target,
                    Target::Camera { camera, .. } if camera == &destination
                )
            })
            .expect("the overdue zone candidate remains a camera chip");
        assert_eq!(chip.assessment, Assessment::NoWindow);
        assert!(chip.band.is_some());
        let expected_geometry = if !is_placed {
            Geometry::Tray {
                camera: destination.clone(),
            }
        } else {
            Geometry::AtDestination {
                camera: destination.clone(),
                reason: GeometryReason::Overdue,
                about: destination.clone(),
            }
        };
        assert_eq!(chip.geometry, expected_geometry);
        let sink = prediction
            .chips
            .iter()
            .find(|chip| chip.target == Target::LeftSite)
            .expect("overdue keeps a sink candidate without a route window");
        assert_eq!(sink.assessment, Assessment::NoWindow);
        assert_eq!(sink.geometry, Geometry::None);
        assert!(
            prediction
                .chips
                .iter()
                .all(|chip| !matches!(chip.assessment, Assessment::Learning { .. }))
        );
    }
}

#[test]
fn overdue_story_does_not_append_a_real_learning_route() {
    let _turn = crate::story::tests::serial();
    let (state, _, hub, _) = crate::story::tests::story_with_learning_route();
    let expected = hub
        .stories()
        .iter()
        .find(|story| matches!(story.state, StoryState::Expected { .. }))
        .expect("the current exit has a ready route");
    let exit = hub
        .engine()
        .exit_zone(expected.id)
        .expect("the current story has an exit zone");
    assert!(
        hub.engine()
            .transit()
            .routes_from(exit)
            .iter()
            .any(|(_, state)| matches!(state, camdeck_sitemap::PairState::Learning { k: 1, .. }))
    );

    let mut overdue = expected.clone();
    overdue.state = StoryState::Overdue;
    overdue.candidates = vec![
        *overdue
            .candidates
            .iter()
            .find(|candidate| matches!(candidate.node, Node::Zone(_)))
            .expect("the ready destination remains a candidate"),
    ];
    let prediction = chips::story_prediction(&overdue, &hub, &[], &state.sitemap.poses, &|_| false);

    assert_eq!(prediction.chips.len(), 1);
    assert!(
        prediction
            .chips
            .iter()
            .all(|chip| !matches!(chip.assessment, Assessment::Learning { .. }))
    );
}

#[test]
fn zone_candidate_without_an_exit_zone_keeps_exit_failure_geometry() {
    let _turn = crate::story::tests::serial();
    let (state, _, hub, _) = crate::story::tests::trained_open_story();
    let mut story = hub
        .stories()
        .iter()
        .find(|story| matches!(story.state, StoryState::Expected { .. }))
        .expect("training leaves an expected story")
        .clone();
    story.id = camdeck_sitemap::StoryId::new(u64::MAX);
    let destination = story
        .candidates
        .iter()
        .find_map(|candidate| match candidate.node {
            Node::Zone(zone) => hub.engine().zones().view_of(zone),
            _ => None,
        })
        .expect("the story has a camera destination")
        .camera
        .clone();

    for (is_placed, expected) in [
        (
            false,
            Geometry::Tray {
                camera: destination.clone(),
            },
        ),
        (
            true,
            Geometry::AtDestination {
                camera: destination.clone(),
                reason: GeometryReason::ExitUnplaced,
                about: story.from.clone(),
            },
        ),
    ] {
        let prediction =
            chips::story_prediction(&story, &hub, &[], &state.sitemap.poses, &|camera| {
                is_placed && camera == &destination
            });
        let chip = prediction
            .chips
            .iter()
            .find(|chip| {
                matches!(
                    &chip.target,
                    Target::Camera { camera, .. } if camera == &destination
                )
            })
            .expect("a zone camera candidate remains without an exit zone");
        assert_eq!(chip.geometry, expected);
    }
}
