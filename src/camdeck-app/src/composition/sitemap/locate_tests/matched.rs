//! The whole way from a turn of the camera to its heading, with the real stitcher and matcher on
//! synthetic pictures. The app runs the same matcher in the helper process.

use std::sync::Arc;

use camdeck_core::traits::PtzVelocity;
use camdeck_pano::stitch::{Budget, locate_frame, stitch_scan};
use camdeck_pano::synth::{FakePtzCamera, FakePtzConfig, Panorama, sweep_right, write_scan};

use super::*;
use crate::composition::scan::Located;

/// The frame of the scan that shows the home place: the middle one of five.
const HOME: usize = 2;
const MAX_ERROR_DEG: f64 = 1.5;

fn turn(cam: &FakePtzCamera, pan: f32, millis: u64) {
    let velocity = PtzVelocity {
        pan,
        tilt: 0.0,
        zoom: 0.0,
    };
    cam.pulse(velocity, Duration::from_millis(millis));
}

fn wrap(deg: f64) -> f64 {
    (deg + 180.0).rem_euclid(360.0) - 180.0
}

#[test]
fn turns_of_the_camera_are_found_again_in_its_pictures() {
    let mut config = FakePtzConfig::basic();
    (config.speed_error, config.jitter) = (0.1, 0.05);
    let cam = FakePtzCamera::new(Arc::new(Panorama::generate(11, 3600, 1800)), config);
    // The scan runs from about 110 to 230 degrees, with home close to the jump at 180.
    turn(&cam, 1.0, 3300);
    let step = Duration::from_millis(900);
    let mut frames = sweep_right(&cam, HOME + 1, 1.0, step);
    let home_truth = cam.true_pose().yaw;
    turn(&cam, 1.0, 900);
    let mut rest = sweep_right(&cam, 2, 1.0, step);
    rest[0].1 = rest[1].1;
    frames.append(&mut rest);
    turn(&cam, -1.0, 1800);
    let tmp = tempfile::tempdir().expect("dir");
    let mut manifest = write_scan(tmp.path(), &frames, 60.0).expect("scan");
    let budget = Budget::new(Duration::from_secs(120));
    let stitch = stitch_scan(tmp.path(), &budget, &mut |_, _, _| {}).expect("stitch");
    manifest.stitch = Some(stitch);
    manifest.frames[0].anchor = Anchor::Preset(2);
    manifest.frames[HOME].anchor = Anchor::Preset(1);
    let home = home_pose(&manifest).expect("the home frame is placed");

    let look = || {
        cam.frame()
            .save(tmp.path().join("frames/live.png"))
            .expect("picture");
        let at = locate_frame(tmp.path(), "frames/live.png", &budget, &mut |_, _, _| {})
            .expect("a match");
        let at = Located {
            yaw: at.yaw,
            pitch: at.pitch,
            inliers: at.inliers,
        };
        match found(&home, LiveOutcome::Located(at)) {
            Found::Fix { turned_deg, .. } => f64::from(turned_deg),
            other => panic!("no heading: {other:?}"),
        }
    };
    let mut crossed = false;
    for (pan, millis) in [(1.0, 1200), (-1.0, 700), (-1.0, 1300), (1.0, 500)] {
        let before = cam.true_pose().yaw;
        turn(&cam, pan, millis);
        let now = cam.true_pose().yaw;
        crossed |= (now - before).abs() > 180.0;
        let error = wrap(look() - (now - home_truth));
        assert!(
            error.abs() < MAX_ERROR_DEG,
            "{pan} {millis}: off by {error}"
        );
    }
    assert!(crossed, "no turn went past 180 degrees");
}
