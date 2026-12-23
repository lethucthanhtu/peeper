//! Which scan folders go after a map scan, on a temporary folder.

use std::path::PathBuf;

use camdeck_core::ids::DeviceId;
use camdeck_pano::manifest::ScanMode;
use time::Duration;
use time::macros::datetime;

use super::super::check::LIVE_FRAME;
use super::super::store::{ScanFolder, ScanStart};
use super::*;
use crate::state::scan::ScanReport;

const T0: OffsetDateTime = datetime!(2026-12-10 08:00:00 UTC);
const MAP: StartOrigin = StartOrigin::Map;

/// A folder of a scan of `camera` that started `minute` minutes after [`T0`] and ended with
/// `outcome`.
fn scan(root: &Path, camera: &str, origin: StartOrigin, minute: i64, outcome: Outcome) -> PathBuf {
    let mut folder = running(root, camera, origin, minute);
    let report = ScanReport {
        device: DeviceId::new(camera),
        mode: ScanMode::Preset,
        outcome,
        abort_reason: None,
        failure: None,
        home_preset: 1,
        frames: Vec::new(),
        skipped_steps: Vec::new(),
        stitch: None,
        moves: 4,
        park_skipped: false,
        home_answered: true,
        parked: Some(true),
        budget_cut: false,
    };
    folder.finish(&report).expect("finish");
    folder.dir().to_owned()
}

/// A folder of a scan that has not ended.
fn running(root: &Path, camera: &str, origin: StartOrigin, minute: i64) -> ScanFolder {
    let start = ScanStart {
        device: &DeviceId::new(camera),
        mode: ScanMode::Preset,
        home_preset: 1,
        hfov_prior_deg: 90.0,
        origin,
    };
    let at = T0 + Duration::minutes(minute);
    ScanFolder::create(root, &start, at, [1, 2, 3]).expect("folder")
}

fn manifest(dir: &Path) -> ScanManifest {
    let text = std::fs::read_to_string(dir.join(MANIFEST_FILE)).expect("read");
    ScanManifest::from_json(&text).expect("parse")
}

/// Rewrites the manifest in `dir`.
fn edit(dir: &Path, change: impl FnOnce(&mut ScanManifest)) {
    let mut m = manifest(dir);
    change(&mut m);
    let json = m.to_json().expect("json");
    std::fs::write(dir.join(MANIFEST_FILE), json).expect("write");
}

/// A link to a folder, as anyone can make one without special rights.
#[cfg(windows)]
fn link(target: &Path, at: &Path) {
    let made = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .args([at, target])
        .output();
    assert!(made.expect("mklink").status.success());
}

#[cfg(unix)]
fn link(target: &Path, at: &Path) {
    std::os::unix::fs::symlink(target, at).expect("symlink");
}

#[test]
fn a_completed_map_scan_replaces_the_older_ones_of_its_camera() {
    let tmp = tempfile::tempdir().expect("tmp");
    let root = tmp.path();
    let done = scan(root, "cam-a", MAP, 0, Outcome::Done);
    let failed = scan(root, "cam-a", MAP, 1, Outcome::Failed);
    let stopped = scan(root, "cam-a", MAP, 2, Outcome::Aborted);
    let newest = scan(root, "cam-a", MAP, 3, Outcome::Done);

    remove_older(root, &manifest(&newest));
    assert!(!done.exists() && !failed.exists() && !stopped.exists());
    assert!(newest.join("frames").is_dir());
}

#[test]
fn a_picture_left_by_a_home_check_changes_nothing() {
    let tmp = tempfile::tempdir().expect("tmp");
    let root = tmp.path();
    let older = scan(root, "cam-a", MAP, 0, Outcome::Done);
    let newest = scan(root, "cam-a", MAP, 1, Outcome::Done);
    std::fs::write(older.join(LIVE_FRAME), b"jpeg").expect("write");
    std::fs::write(newest.join(LIVE_FRAME), b"jpeg").expect("write");

    remove_older(root, &manifest(&newest));
    assert!(!older.exists() && newest.is_dir());
    assert!(manifest(&newest).frames.is_empty());
}

#[test]
fn a_scan_that_did_not_complete_removes_nothing() {
    for outcome in [Outcome::Failed, Outcome::Aborted] {
        let tmp = tempfile::tempdir().expect("tmp");
        let old = scan(tmp.path(), "cam-a", MAP, 0, Outcome::Done);
        let newest = scan(tmp.path(), "cam-a", MAP, 1, outcome);
        remove_older(tmp.path(), &manifest(&newest));
        assert!(old.exists() && newest.exists(), "{outcome:?}");
    }
}

#[test]
fn a_scan_of_the_user_removes_nothing() {
    let tmp = tempfile::tempdir().expect("tmp");
    let old = scan(tmp.path(), "cam-a", MAP, 0, Outcome::Done);
    let newest = scan(tmp.path(), "cam-a", StartOrigin::Dialog, 1, Outcome::Done);
    remove_older(tmp.path(), &manifest(&newest));
    assert!(old.exists());
}

#[test]
fn everything_that_is_not_an_older_map_scan_of_the_camera_stays() {
    let tmp = tempfile::tempdir().expect("tmp");
    let root = &tmp.path().join("scans");
    let map_scan = |minute| scan(root, "cam-a", MAP, minute, Outcome::Done);

    let dialog = scan(root, "cam-a", StartOrigin::Dialog, 0, Outcome::Done);
    let other_camera = scan(root, "cam-b", MAP, 1, Outcome::Done);
    let no_origin = map_scan(2);
    edit(&no_origin, |m| m.origin = None);
    let unreadable = map_scan(3);
    std::fs::write(unreadable.join(MANIFEST_FILE), "{").expect("write");
    let no_manifest = map_scan(4);
    std::fs::remove_file(no_manifest.join(MANIFEST_FILE)).expect("remove");
    let renamed = root.join("my copy");
    std::fs::rename(map_scan(5), &renamed).expect("rename");
    let odd_time = map_scan(6);
    edit(&odd_time, |m| m.created = "yesterday".to_owned());
    let unknown = root.join("notes");
    std::fs::create_dir(&unknown).expect("mkdir");
    let file = root.join("notes.txt");
    std::fs::write(&file, "x").expect("write");

    // A link with the right name to a scan kept elsewhere: neither the link nor its target goes.
    let elsewhere = scan(&tmp.path().join("else"), "cam-a", MAP, 7, Outcome::Done);
    let linked = root.join(elsewhere.file_name().expect("name"));
    link(&elsewhere, &linked);

    let newest = map_scan(10);
    let newer = running(root, "cam-a", MAP, 11);
    remove_older(root, &manifest(&newest));
    let stay = [
        &dialog,
        &other_camera,
        &no_origin,
        &unreadable,
        &no_manifest,
        &renamed,
        &odd_time,
        &unknown,
        &file,
        &linked,
        &elsewhere,
        &newest,
    ];
    for path in stay {
        assert!(path.exists(), "{path:?}");
    }
    assert!(newer.dir().exists(), "a scan that still runs");
    assert!(elsewhere.join(MANIFEST_FILE).exists());
}

#[test]
fn a_missing_scans_folder_is_no_problem() {
    let tmp = tempfile::tempdir().expect("tmp");
    let newest = scan(tmp.path(), "cam-a", MAP, 0, Outcome::Done);
    remove_older(&tmp.path().join("gone"), &manifest(&newest));
    assert!(newest.exists());
}
