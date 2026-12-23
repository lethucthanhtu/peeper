//! Scan folder names, the hashed camera reference and the manifest's life cycle.

use camdeck_pano::manifest::{MANIFEST_FILE, ScanManifest};
use time::macros::datetime;

use super::*;
use crate::state::scan::AbortReason;

const AT: OffsetDateTime = datetime!(2026-12-10 08:09:10 +07:00);

fn start(device: &DeviceId) -> ScanStart<'_> {
    ScanStart {
        device,
        mode: ScanMode::Preset,
        home_preset: 1,
        hfov_prior_deg: 90.0,
        origin: StartOrigin::Dialog,
    }
}

fn read(folder: &ScanFolder) -> ScanManifest {
    let text = std::fs::read_to_string(folder.dir().join(MANIFEST_FILE)).expect("read");
    ScanManifest::from_json(&text).expect("parse")
}

#[test]
fn a_scan_id_is_the_utc_time_and_four_base32_characters() {
    assert_eq!(scan_id(AT, [0, 0, 0]).expect("id"), "20261210-010910-aaaa");
    assert_eq!(
        scan_id(AT, [0xff, 0xff, 0xff]).expect("id"),
        "20261210-010910-7777"
    );
    assert_eq!(
        scan_id(AT, [0x08, 0x42, 0x10]).expect("id"),
        "20261210-010910-bbbb"
    );
}

#[test]
fn the_manifest_never_holds_the_camera_id() {
    let device = DeviceId::new("SERIAL123456");
    let r = device_ref(&device);
    assert_eq!(r.len(), 16);
    assert!(r.chars().all(|c| c.is_ascii_hexdigit()));
    assert!(!r.contains("SERIAL") && !r.contains("123456"));
    assert_eq!(r, device_ref(&device), "stable across scans");
    assert_ne!(r, device_ref(&DeviceId::new("SERIAL123457")));
}

#[test]
fn a_new_folder_says_it_was_interrupted_until_it_finishes() {
    let tmp = tempfile::tempdir().expect("tmp");
    let device = DeviceId::new("cam-a");
    let mut folder = ScanFolder::create(tmp.path(), &start(&device), AT, [0, 0, 0]).expect("new");
    assert!(folder.dir().join("frames").is_dir());
    let m = read(&folder);
    assert_eq!(m.id, "20261210-010910-aaaa");
    assert_eq!(m.created, "2026-12-10T01:09:10Z");
    assert_eq!(m.origin, Some(StartOrigin::Dialog));
    assert_eq!(
        (m.outcome, m.abort_reason.as_deref()),
        (Outcome::Aborted, Some(INTERRUPTED))
    );
    assert_ne!(m.device_id, "cam-a");

    let report = ScanReport {
        device: device.clone(),
        mode: ScanMode::Preset,
        outcome: Outcome::Aborted,
        abort_reason: Some(AbortReason::Stopped),
        failure: None,
        home_preset: 1,
        frames: Vec::new(),
        skipped_steps: vec![3],
        stitch: None,
        moves: 2,
        park_skipped: false,
        parked: Some(false),
        home_answered: false,
        budget_cut: false,
    };
    folder.finish(&report).expect("finish");
    let m = read(&folder);
    assert_eq!(m.abort_reason.as_deref(), Some(AbortReason::Stopped.code()));
    assert_eq!(m.exclusions.skipped_steps, vec![3]);
    assert_eq!(
        m.parked,
        Some(false),
        "a failed park is kept in the manifest"
    );
}

#[test]
fn a_store_error_logs_its_kind_without_the_folder() {
    let e = StoreError::from(std::io::Error::new(
        std::io::ErrorKind::PermissionDenied,
        "denied: X:/data/scans/folder",
    ));
    let kind = e.kind();
    assert!(!kind.contains("scans"), "{kind}");
    assert_eq!(kind, std::io::ErrorKind::PermissionDenied.to_string());
}
