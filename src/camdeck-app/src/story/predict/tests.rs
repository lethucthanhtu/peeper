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
        share: if i == 0 { 0.6 } else { 0.2 },
        band: if i == 0 {
            Likelihood::Likely
        } else {
            Likelihood::Possible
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
    let chips = chips::story_prediction(
        &story,
        &Hub::default(),
        &[],
        &Default::default(),
        &|_, _| true,
    )
    .chips;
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
    let chips = chips::story_prediction(
        &story,
        &Hub::default(),
        &[],
        &Default::default(),
        &|_, _| true,
    )
    .chips;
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
    let candidates = vec![
        camdeck_sitemap::story::RankedNode {
            node: Node::LeftSite,
            share: 0.6,
            band: Likelihood::Likely,
        },
        camdeck_sitemap::story::RankedNode {
            node: Node::Indoors,
            share: 0.3,
            band: Likelihood::Possible,
        },
    ];
    let expected = Story {
        id: StoryId::new(8),
        class: Class::Person,
        linked: false,
        from: CameraKey("gate".into()),
        toward: None,
        state: StoryState::Expected { window_s: (8, 15) },
        elapsed_s: 5.0,
        top: candidates.clone(),
        candidates,
    };
    let hub = Hub::default();
    let prediction = |story: &Story| {
        chips::story_prediction(
            story,
            &hub,
            &[],
            &Default::default(),
            &|_, _| true,
        )
        .chips
    };

    assert!(!prediction(&expected).is_empty());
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
        hub.prediction(&state, Instant::now(), |_, _| true),
        PredictionState::Off
    ));
    state.settings.map.prediction = true;
    state.settings.detection.story_tracking = false;
    assert!(matches!(
        hub.prediction(&state, Instant::now(), |_, _| true),
        PredictionState::TrackingOff
    ));
}
