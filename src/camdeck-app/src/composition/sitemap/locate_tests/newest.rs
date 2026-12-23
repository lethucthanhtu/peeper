use camdeck_pano::manifest::{
    Exclusions, FramePose, FrameRecord, MANIFEST_FILE, MANIFEST_VERSION, ScanMode, StitchResult,
    StitchStatus,
};
use sha2::{Digest, Sha256};

use super::*;

/// The camera as the manifest names it; the scan store keeps this hash to itself.
fn device_ref(device: &DeviceId) -> String {
    let mut h = Sha256::new();
    h.update(b"camdeck-scan-device\0");
    h.update(device.as_str().as_bytes());
    hex::encode(&h.finalize()[..8])
}

/// A finished scan of `camera` whose home frame (preset 1) points at `yaw`.
fn scan_of(camera: &DeviceId, created: &str, yaw: f64) -> ScanManifest {
    ScanManifest {
        version: MANIFEST_VERSION,
        id: "20261210-000000-aaaa".into(),
        device_id: device_ref(camera),
        created: created.into(),
        mode: ScanMode::Preset,
        outcome: ScanOutcome::Done,
        abort_reason: None,
        hfov_prior_deg: 90.0,
        home_preset: Some(1),
        exclusions: Exclusions::default(),
        frames: vec![FrameRecord {
            index: 0,
            file: "frames/00.jpg".into(),
            anchor: Anchor::Preset(1),
            captured: created.into(),
            settle_ms: 1000,
            unstable: false,
            masks: Vec::new(),
            pulse: None,
            measured_shift: None,
        }],
        stitch: Some(StitchResult {
            status: StitchStatus::Ok,
            focal_px: 1000.0,
            hfov_deg: None,
            width: 4000,
            height: 1000,
            yaw_range_deg: [-90.0, 90.0],
            pitch_range_deg: [-20.0, 20.0],
            poses: vec![FramePose {
                index: 0,
                yaw,
                pitch: 2.0,
                roll: 0.0,
                confidence: 1.0,
            }],
            unregistered: Vec::new(),
        }),
        parked: None,
        origin: None,
    }
}

fn put(root: &Path, name: &str, manifest: &ScanManifest) {
    let dir = root.join(name);
    std::fs::create_dir_all(&dir).expect("dir");
    std::fs::write(dir.join(MANIFEST_FILE), manifest.to_json().expect("json")).expect("manifest");
}

fn yaw_of(root: &Path) -> Option<f64> {
    newest_scan(root, &camera()).map(|scan| scan.home.yaw)
}

#[test]
fn the_newest_scan_is_picked_by_time_and_not_by_text() {
    let tmp = tempfile::tempdir().expect("tmp");
    // 03:00 UTC sorts after 05:00 UTC as text, yet it is the earlier moment.
    put(
        tmp.path(),
        "z-earlier",
        &scan_of(&camera(), "2026-12-10T10:00:00+07:00", 10.0),
    );
    put(
        tmp.path(),
        "a-later",
        &scan_of(&camera(), "2026-12-10T05:00:00Z", 20.0),
    );
    let scan = newest_scan(tmp.path(), &camera()).expect("a scan");
    assert_eq!(
        scan.home,
        HomePose {
            yaw: 20.0,
            pitch: 2.0
        }
    );
    assert!(scan.dir.ends_with("a-later"));
}

#[test]
fn a_newer_scan_of_another_camera_is_ignored() {
    let tmp = tempfile::tempdir().expect("tmp");
    put(
        tmp.path(),
        "mine",
        &scan_of(&camera(), "2026-12-10T05:00:00Z", 10.0),
    );
    let other = DeviceId::new("cam-2");
    put(
        tmp.path(),
        "theirs",
        &scan_of(&other, "2026-12-11T05:00:00Z", 99.0),
    );
    assert_eq!(yaw_of(tmp.path()), Some(10.0));
}

#[test]
fn an_aborted_or_failed_scan_is_ignored() {
    let tmp = tempfile::tempdir().expect("tmp");
    put(
        tmp.path(),
        "done",
        &scan_of(&camera(), "2026-12-10T05:00:00Z", 10.0),
    );
    for (name, outcome) in [
        ("aborted", ScanOutcome::Aborted),
        ("failed", ScanOutcome::Failed),
    ] {
        let mut newer = scan_of(&camera(), "2026-12-11T05:00:00Z", 99.0);
        newer.outcome = outcome;
        put(tmp.path(), name, &newer);
    }
    assert_eq!(yaw_of(tmp.path()), Some(10.0));
}

#[test]
fn a_camera_with_only_unfinished_scans_has_none() {
    let tmp = tempfile::tempdir().expect("tmp");
    let mut aborted = scan_of(&camera(), "2026-12-10T05:00:00Z", 10.0);
    aborted.outcome = ScanOutcome::Aborted;
    put(tmp.path(), "aborted", &aborted);
    assert_eq!(yaw_of(tmp.path()), None);
}

#[test]
fn a_scan_that_cannot_place_the_home_frame_gives_nothing() {
    type Break = fn(&mut ScanManifest);
    let cases: [(&str, Break); 7] = [
        ("no stitch", |m| m.stitch = None),
        ("failed stitch", |m| {
            if let Some(s) = m.stitch.as_mut() {
                s.status = StitchStatus::Failed;
            }
        }),
        ("no home preset", |m| m.home_preset = None),
        ("no frame at the home preset", |m| {
            m.frames[0].anchor = Anchor::Preset(2)
        }),
        ("home frame not registered", |m| {
            if let Some(s) = m.stitch.as_mut() {
                s.unregistered = vec![0];
            }
        }),
        ("home frame without a pose", |m| {
            if let Some(s) = m.stitch.as_mut() {
                s.poses.clear();
            }
        }),
        ("camera positions are known", |m| {
            let mut absolute = m.frames[0].clone();
            absolute.index = 1;
            absolute.anchor = Anchor::Absolute {
                pan: 0.1,
                tilt: 0.2,
                zoom: 0.0,
            };
            m.frames.push(absolute);
        }),
    ];
    for (why, spoil) in cases {
        let tmp = tempfile::tempdir().expect("tmp");
        let mut scan = scan_of(&camera(), "2026-12-10T05:00:00Z", 10.0);
        spoil(&mut scan);
        put(tmp.path(), "scan", &scan);
        assert_eq!(yaw_of(tmp.path()), None, "{why}");
    }
}

#[test]
fn an_older_good_scan_is_no_stand_in_for_the_newest() {
    let tmp = tempfile::tempdir().expect("tmp");
    put(
        tmp.path(),
        "old",
        &scan_of(&camera(), "2026-12-10T05:00:00Z", 10.0),
    );
    let mut newest = scan_of(&camera(), "2026-12-11T05:00:00Z", 99.0);
    newest.stitch = None;
    put(tmp.path(), "new", &newest);
    assert_eq!(yaw_of(tmp.path()), None);
}

#[test]
fn a_scan_with_a_bad_time_is_skipped() {
    let tmp = tempfile::tempdir().expect("tmp");
    put(
        tmp.path(),
        "good",
        &scan_of(&camera(), "2026-12-10T05:00:00Z", 10.0),
    );
    put(tmp.path(), "bad", &scan_of(&camera(), "yesterday", 99.0));
    assert_eq!(yaw_of(tmp.path()), Some(10.0));
}

#[test]
fn stray_files_and_a_missing_folder_are_no_scan() {
    let tmp = tempfile::tempdir().expect("tmp");
    std::fs::write(tmp.path().join("notes.txt"), "x").expect("file");
    assert_eq!(yaw_of(tmp.path()), None);
    assert_eq!(yaw_of(&tmp.path().join("missing")), None);
}
