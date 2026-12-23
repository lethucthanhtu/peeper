//! Which frame of a scan says where home is, from fake manifests.

use camdeck_pano::manifest::{FramePose, FrameRecord, StitchResult};

use super::*;

fn pose(index: u32, yaw: f64) -> FramePose {
    FramePose {
        index,
        yaw,
        pitch: 2.0,
        roll: 0.0,
        confidence: 1.0,
    }
}

fn record(index: u32, preset: u32) -> FrameRecord {
    FrameRecord {
        index,
        file: format!("frames/{index:02}.jpg"),
        anchor: Anchor::Preset(preset),
        captured: "2026-12-10T01:09:11Z".into(),
        settle_ms: 1000,
        unstable: false,
        masks: Vec::new(),
        pulse: None,
        measured_shift: None,
    }
}

/// Frame 0 at preset 5 and frame 1 at preset 1 (home); the poses are listed in the order given.
fn manifest(poses: Vec<FramePose>, unregistered: Vec<u32>) -> ScanManifest {
    let json = r#"{"version":1,"id":"a","device_id":"b","created":"c","mode":"preset",
        "outcome":"done","hfov_prior_deg":90.0,"home_preset":1,"exclusions":{},"frames":[]}"#;
    let mut m = ScanManifest::from_json(json).expect("manifest");
    m.frames = vec![record(0, 5), record(1, 1)];
    m.stitch = Some(StitchResult {
        status: StitchStatus::Ok,
        focal_px: 800.0,
        hfov_deg: None,
        width: 4000,
        height: 1000,
        yaw_range_deg: [-90.0, 90.0],
        pitch_range_deg: [-20.0, 20.0],
        poses,
        unregistered,
    });
    m
}

#[test]
fn the_home_frame_is_found_by_its_index_and_not_its_place_in_the_list() {
    let m = manifest(vec![pose(1, 40.0), pose(0, -30.0)], Vec::new());
    assert_eq!(
        home_pose(&m),
        Some(HomePose {
            yaw: 40.0,
            pitch: 2.0
        })
    );
}

#[test]
fn a_home_frame_that_was_not_placed_gives_no_pose_and_no_stand_in() {
    assert_eq!(home_pose(&manifest(vec![pose(0, 0.0)], Vec::new())), None);
    assert_eq!(
        home_pose(&manifest(vec![pose(0, 0.0), pose(1, 9.0)], vec![1])),
        None
    );
}

#[test]
fn a_scan_without_a_home_preset_or_a_good_stitch_gives_no_pose() {
    let mut m = manifest(vec![pose(1, 40.0)], Vec::new());
    m.home_preset = None;
    assert_eq!(home_pose(&m), None);
    let mut m = manifest(vec![pose(1, 40.0)], Vec::new());
    m.home_preset = Some(7);
    assert_eq!(home_pose(&m), None);
    let mut m = manifest(vec![pose(1, 40.0)], Vec::new());
    m.stitch.as_mut().expect("stitch").status = StitchStatus::Failed;
    assert_eq!(home_pose(&m), None);
    m.stitch = None;
    assert_eq!(home_pose(&m), None);
}

#[test]
fn a_scan_without_a_frame_at_its_home_preset_gives_no_pose() {
    // Every frame is placed, so any stand-in for the missing home frame would give a pose.
    let mut m = manifest(vec![pose(0, 0.0), pose(1, 40.0)], Vec::new());
    assert!(home_pose(&m).is_some());
    m.home_preset = Some(7);
    assert_eq!(home_pose(&m), None);
}

#[test]
fn a_home_pose_that_is_not_finite_is_no_pose() {
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let mut m = manifest(vec![pose(0, 0.0), pose(1, bad)], Vec::new());
        assert_eq!(home_pose(&m), None, "yaw {bad}");
        let home = &mut m.stitch.as_mut().expect("stitch").poses[1];
        (home.yaw, home.pitch) = (40.0, bad);
        assert_eq!(home_pose(&m), None, "pitch {bad}");
    }
}
