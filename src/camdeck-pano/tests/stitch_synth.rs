//! The stitcher on synthetic sweeps (ADR-0046 section 9): clean, with open-loop speed error and
//! jitter, with a broken chain, and locating a new picture.

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test code")]

mod common;

use std::time::Duration;

use camdeck_pano::geom::FrameGeometry;
use camdeck_pano::manifest::{ScanManifest, StitchStatus};
use camdeck_pano::stitch::{Budget, StitchError, locate_frame, stitch_scan};
use camdeck_pano::synth::{FakePtzCamera, FakePtzConfig};
use common::{camera, scene, sweep, write};

/// Accuracy targets (ADR-0046 implementation notes), in degrees: yaw of every frame against the
/// true step from frame 0, and pitch against the level horizon.
const CLEAN_YAW_DEG: f64 = 0.75;
const OPEN_LOOP_YAW_DEG: f64 = 1.5;
const MAX_PITCH_ERROR_DEG: f64 = 1.0;

fn budget() -> Budget {
    Budget::new(Duration::from_secs(120))
}

/// Stitches and checks every solved pose against the true one, relative to frame 0.
fn check_accuracy(holds: &[u64], speed_error: f64, jitter: f64, max_yaw_deg: f64) -> f64 {
    let pano = scene();
    let cam = camera(&pano, speed_error, jitter);
    let (frames, truth) = sweep(&cam, holds);
    let dir = tempfile::tempdir().expect("dir");
    write(dir.path(), &frames);
    let result = stitch_scan(dir.path(), &budget(), &mut |_, _, _| {}).expect("stitch");
    assert_eq!(result.status, StitchStatus::Ok);
    assert_eq!(
        result.poses.len(),
        frames.len(),
        "every frame placed: {:?}",
        result.unregistered
    );
    let first = &result.poses[0];
    let mut worst: f64 = 0.0;
    for (pose, t) in result.poses.iter().zip(&truth) {
        let step = (pose.yaw - first.yaw) - (t.yaw - truth[0].yaw);
        worst = worst.max(step.abs());
        assert!(
            step.abs() < max_yaw_deg,
            "frame {}: yaw off by {step:.2} degrees",
            pose.index
        );
        assert!(
            pose.pitch.abs() < MAX_PITCH_ERROR_DEG,
            "frame {}: pitch {:.2}",
            pose.index,
            pose.pitch
        );
        assert!(
            pose.confidence > 0.3,
            "frame {}: confidence {:.2}",
            pose.index,
            pose.confidence
        );
    }
    // The outputs exist and the manifest was updated.
    assert!(
        dir.path().join("panorama.jpg").is_file()
            && dir.path().join("panorama_preview.jpg").is_file()
    );
    let manifest = ScanManifest::from_json(
        &std::fs::read_to_string(dir.path().join("scan.json")).expect("read"),
    )
    .expect("parse");
    assert_eq!(
        manifest.stitch.as_ref().map(|s| s.width),
        Some(result.width)
    );
    worst
}

#[test]
fn a_clean_sweep_is_placed_within_the_accuracy_target() {
    let worst = check_accuracy(&[1000, 1000, 1000, 1000, 1000], 0.0, 0.0, CLEAN_YAW_DEG);
    eprintln!("clean sweep: worst yaw error {worst:.3} degrees");
}

#[test]
fn the_result_carries_the_field_of_view_of_one_frame_not_of_the_panorama() {
    let pano = scene();
    let cam = camera(&pano, 0.0, 0.0);
    let (frames, _) = sweep(&cam, &[1000, 1000, 1000]);
    let dir = tempfile::tempdir().expect("dir");
    write(dir.path(), &frames);
    let result = stitch_scan(dir.path(), &budget(), &mut |_, _, _| {}).expect("stitch");
    let frame_width = f64::from(frames[0].0.width());
    let from_frame = 2.0 * (frame_width / 2.0 / result.focal_px).atan().to_degrees();
    let from_panorama = 2.0
        * (f64::from(result.width) / 2.0 / result.focal_px)
            .atan()
            .to_degrees();
    let hfov = result.hfov_deg.expect("hfov");
    assert!((hfov - from_frame).abs() < 1e-9, "{hfov} vs {from_frame}");
    assert!(
        (hfov - from_panorama).abs() > 20.0,
        "the panorama width must give another answer: {from_panorama}"
    );
    // The synthetic camera really sees 60 degrees.
    assert!((hfov - 60.0).abs() < 2.0, "{hfov}");
}

#[test]
fn the_field_of_view_is_right_for_frames_wider_than_the_working_size() {
    // The stitcher matches pictures 1024 pixels wide at most, so the focal length it solves has
    // to be scaled back to the full frame.
    let pano = scene();
    let config = FakePtzConfig {
        geometry: FrameGeometry::from_hfov(1280, 720, 60.0),
        ..FakePtzConfig::basic()
    };
    let cam = FakePtzCamera::new(pano, config);
    let (frames, _) = sweep(&cam, &[1000, 1000, 1000]);
    assert_eq!(frames[0].0.width(), 1280);
    let dir = tempfile::tempdir().expect("dir");
    write(dir.path(), &frames);
    let result = stitch_scan(dir.path(), &budget(), &mut |_, _, _| {}).expect("stitch");
    let hfov = result.hfov_deg.expect("hfov");
    assert!((hfov - 60.0).abs() < 2.0, "{hfov}");
}

#[test]
fn open_loop_speed_error_and_jitter_do_not_fool_the_stitcher() {
    // The camera runs 25% fast with 10% jitter, so the planned 30 degrees per pulse is really
    // 33 to 41 degrees. Only the pictures can tell.
    let worst = check_accuracy(
        &[1000, 1000, 1000, 1000, 1000],
        0.25,
        0.10,
        OPEN_LOOP_YAW_DEG,
    );
    eprintln!("speed error and jitter: worst yaw error {worst:.3} degrees");
}

#[test]
fn frames_that_do_not_overlap_are_refused_not_guessed() {
    let pano = scene();
    let cam = camera(&pano, 0.0, 0.0);
    // 2.5 s at 30 deg/s is 75 degrees: more than the 60 degree view, so no frame touches the next.
    let (frames, _) = sweep(&cam, &[2500, 2500, 2500]);
    let dir = tempfile::tempdir().expect("dir");
    write(dir.path(), &frames);
    let err = stitch_scan(dir.path(), &budget(), &mut |_, _, _| {}).expect_err("no chain");
    assert!(matches!(err, StitchError::ChainBroken { .. }), "{err}");
    assert!(
        !dir.path().join("panorama.jpg").exists(),
        "nothing is written on failure"
    );
}

#[test]
fn two_separate_groups_are_a_broken_chain() {
    let pano = scene();
    let cam = camera(&pano, 0.0, 0.0);
    // Frames 0-1 overlap, a 90 degree jump, frames 2-3 overlap: the gap in between is unknown.
    let (frames, _) = sweep(&cam, &[1000, 3000, 1000]);
    let dir = tempfile::tempdir().expect("dir");
    write(dir.path(), &frames);
    match stitch_scan(dir.path(), &budget(), &mut |_, _, _| {}) {
        Err(StitchError::ChainBroken { groups }) => {
            assert_eq!(groups, vec![vec![0, 1], vec![2, 3]])
        }
        other => panic!(
            "expected a broken chain, got {:?}",
            other.map(|r| r.poses.len())
        ),
    }
}

#[test]
fn one_loose_frame_is_reported_unregistered_and_the_rest_is_stitched() {
    let pano = scene();
    let cam = camera(&pano, 0.0, 0.0);
    let (frames, _) = sweep(&cam, &[1000, 1000, 3000]);
    let dir = tempfile::tempdir().expect("dir");
    write(dir.path(), &frames);
    let result = stitch_scan(dir.path(), &budget(), &mut |_, _, _| {}).expect("stitch");
    assert_eq!(result.unregistered, vec![3]);
    assert_eq!(result.poses.len(), 3);
}

#[test]
fn a_new_picture_is_located_on_the_stitched_scan() {
    let pano = scene();
    let cam = camera(&pano, 0.1, 0.05);
    let (frames, truth) = sweep(&cam, &[1000, 1000, 1000]);
    let dir = tempfile::tempdir().expect("dir");
    let manifest = write(dir.path(), &frames);
    stitch_scan(dir.path(), &budget(), &mut |_, _, _| {}).expect("stitch");
    // A new picture between the third and fourth frames.
    cam.pulse(
        camdeck_core::traits::PtzVelocity {
            pan: 0.5,
            tilt: 0.0,
            zoom: 0.0,
        },
        Duration::from_millis(1000),
    );
    let new = cam.frame();
    new.save(dir.path().join("frames/new.png")).expect("save");
    let at =
        locate_frame(dir.path(), "frames/new.png", &budget(), &mut |_, _, _| {}).expect("locate");
    let expected = cam.true_pose().yaw - truth[0].yaw;
    assert!(
        (at.yaw - expected).abs() < 1.5,
        "yaw {:.2} vs {expected:.2}",
        at.yaw
    );
    assert!(at.pitch.abs() < 1.5 && at.inliers >= 25);
    assert_eq!(manifest.frames.len(), 4);
    // A picture of something else cannot be placed.
    let other = camdeck_pano::synth::Panorama::generate(99, 3600, 1800);
    let geo = camdeck_pano::geom::FrameGeometry::from_hfov(640, 360, 60.0);
    let stranger = camdeck_pano::synth::render_view(
        &other,
        &camdeck_pano::geom::Pose::new(10.0, 0.0),
        &geo,
        &Default::default(),
    );
    stranger
        .save(dir.path().join("frames/other.png"))
        .expect("save");
    let err = locate_frame(dir.path(), "frames/other.png", &budget(), &mut |_, _, _| {})
        .expect_err("no match");
    assert!(matches!(err, StitchError::NoMatch), "{err}");
}

#[test]
fn the_stitcher_only_reads_inside_the_scan_folder() {
    let pano = scene();
    let cam = camera(&pano, 0.0, 0.0);
    let (frames, _) = sweep(&cam, &[1000]);
    let dir = tempfile::tempdir().expect("dir");
    let mut manifest = write(dir.path(), &frames);
    manifest.frames[1].file = "../outside.jpg".into();
    std::fs::write(
        dir.path().join("scan.json"),
        manifest.to_json().expect("json"),
    )
    .expect("write");
    let err = stitch_scan(dir.path(), &budget(), &mut |_, _, _| {}).expect_err("unsafe path");
    assert!(matches!(err, StitchError::BadScan(_)), "{err}");
}
