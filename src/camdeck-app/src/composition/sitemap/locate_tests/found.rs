//! What the helper's answer means for the heading.

use std::sync::Arc;

use camdeck_core::traits::PtzVelocity;
use camdeck_pano::geom::equirect::wrap_deg;
use camdeck_pano::synth::{FakePtzCamera, FakePtzConfig, Panorama};

use super::*;
use crate::composition::scan::{Located, Reason};

const HOME: HomePose = HomePose {
    yaw: 10.0,
    pitch: 2.0,
};

fn at(yaw: f64, pitch: f64) -> LiveOutcome {
    LiveOutcome::Located(Located {
        yaw,
        pitch,
        inliers: 40,
    })
}

fn turned(home: &HomePose, outcome: LiveOutcome) -> (f32, bool) {
    match found(home, outcome) {
        Found::Fix { turned_deg, home } => (turned_deg, home),
        other => panic!("no heading: {other:?}"),
    }
}

/// The camera turns right from its home place, whose frame sits near the panorama's edge, and
/// the answer comes in the panorama's own yaw, which jumps from 180 to -180 on the way.
#[test]
fn a_turn_to_the_right_is_positive_also_across_the_edge_of_the_panorama() {
    let pano = Arc::new(Panorama::generate(11, 360, 180));
    let cam = FakePtzCamera::new(pano, FakePtzConfig::basic());
    let home = HomePose {
        yaw: 170.0,
        pitch: 0.0,
    };
    let pan = |pan| PtzVelocity {
        pan,
        tilt: 0.0,
        zoom: 0.0,
    };
    for (velocity, expected) in [
        (1.0, 30.0),
        (1.0, 60.0),
        (-1.0, 30.0),
        (-1.0, 0.0),
        (-1.0, -30.0),
    ] {
        cam.pulse(pan(velocity), Duration::from_secs(1));
        let yaw = wrap_deg(home.yaw + cam.true_pose().yaw);
        let (turned, _) = turned(&home, at(yaw, 0.0));
        assert!((turned - expected).abs() < 0.01, "{turned} for {expected}");
    }
}

#[test]
fn only_a_picture_of_the_home_place_says_home() {
    assert_eq!(turned(&HOME, at(11.4, 2.0)), (1.4, true));
    assert_eq!(turned(&HOME, at(11.6, 2.0)), (1.6, false));
    assert_eq!(turned(&HOME, at(8.4, 2.0)), (-1.6, false));
}

#[test]
fn a_picture_far_off_in_pitch_is_no_answer() {
    assert_eq!(turned(&HOME, at(10.0, 6.9)), (0.0, true));
    assert_eq!(found(&HOME, at(10.0, 7.1)), Found::NotNow);
    assert_eq!(found(&HOME, at(60.0, -3.1)), Found::NotNow);
}

#[test]
fn only_a_failure_that_may_pass_is_tried_again() {
    for why in [
        Reason::NoMatch,
        Reason::NoFrame,
        Reason::TimeLimit,
        Reason::Crashed,
    ] {
        assert_eq!(found(&HOME, LiveOutcome::NotLocated(why)), Found::NotNow);
    }
    for why in [
        Reason::NoStitch,
        Reason::FolderMissing,
        Reason::SizeMismatch,
        Reason::Masking,
        Reason::Helper,
    ] {
        assert_eq!(found(&HOME, LiveOutcome::NotLocated(why)), Found::Never);
    }
}
