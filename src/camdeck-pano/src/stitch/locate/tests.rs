use std::time::Duration;

use super::*;

fn locate_with(stitch: &str) -> Result<Location, StitchError> {
    let dir = tempfile::tempdir().expect("dir");
    let manifest = format!(
        r#"{{"version":1,"id":"s","device_id":"d","created":"t","mode":"relative","outcome":"done",
        "hfov_prior_deg":90.0,"exclusions":{{}},"frames":[],"stitch":{stitch}}}"#
    );
    std::fs::write(dir.path().join("scan.json"), manifest).expect("manifest");
    let budget = Budget::new(Duration::from_secs(5));
    locate_frame(dir.path(), "x.png", &budget, &mut |_, _, _| {})
}

fn stitch_json(status: &str, focal: f64, poses: usize) -> String {
    let pose = r#"{"index":0,"yaw":0.0,"pitch":0.0,"roll":0.0,"confidence":1.0}"#;
    format!(
        r#"{{"status":"{status}","focal_px":{focal},"width":10,"height":5,"yaw_range_deg":[-1.0,1.0],
        "pitch_range_deg":[-1.0,1.0],"poses":[{}],"unregistered":[]}}"#,
        vec![pose; poses].join(",")
    )
}

#[test]
fn a_failed_or_unusable_stitch_section_is_refused_up_front() {
    for (stitch, what) in [
        (stitch_json("failed", 800.0, 2), "did not stitch"),
        (stitch_json("ok", 0.0, 2), "focal"),
        (stitch_json("ok", -5.0, 2), "focal"),
        (stitch_json("ok", 800.0, MAX_FRAMES + 1), ""),
    ] {
        match locate_with(&stitch) {
            Err(StitchError::BadScan(m)) => assert!(m.contains(what), "{m}"),
            Err(StitchError::TooManyFrames { .. }) if what.is_empty() => {}
            other => panic!("{what}: {other:?}"),
        }
    }
}
