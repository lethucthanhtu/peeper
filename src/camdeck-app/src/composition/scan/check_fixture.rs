//! A scan folder on disk, a fake helper and a mask detector for the live check tests.

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use camdeck_core::sync::lock;
use camdeck_pano::manifest::{
    Anchor, Exclusions, FramePose, FrameRecord, MANIFEST_FILE, MANIFEST_VERSION,
    Outcome as ScanOutcome, ScanManifest, ScanMode, StitchResult, StitchStatus,
};
use image::RgbImage;

use super::super::super::stub::Stub;
use super::super::{Located, Outcome, SharedDetector, StitchError, locate_with};
use crate::detect::Detection;
use crate::detect::privacy::{MaskDetector, PrivacyError};

pub(super) const STORED: (u32, u32) = (64, 48);
pub(super) const RED: [u8; 3] = [200, 0, 0];

pub(super) fn at(inliers: u32) -> Result<Located, StitchError> {
    Ok(Located {
        yaw: 12.5,
        pitch: -3.0,
        inliers,
    })
}

pub(super) fn stitched(status: StitchStatus, focal_px: f64) -> StitchResult {
    StitchResult {
        status,
        focal_px,
        hfov_deg: None,
        width: 4000,
        height: 1000,
        yaw_range_deg: [-90.0, 90.0],
        pitch_range_deg: [-20.0, 20.0],
        poses: vec![FramePose {
            index: 0,
            yaw: 0.0,
            pitch: 0.0,
            roll: 0.0,
            confidence: 1.0,
        }],
        unregistered: Vec::new(),
    }
}

/// A scan folder whose one stored frame is `STORED` pixels and whose stitch is `stitch`.
pub(super) fn scan(stitch: Option<StitchResult>) -> tempfile::TempDir {
    let tmp = tempfile::tempdir().expect("tmp");
    std::fs::create_dir(tmp.path().join("frames")).expect("frames");
    RgbImage::from_pixel(STORED.0, STORED.1, image::Rgb(RED))
        .save(tmp.path().join("frames/00.jpg"))
        .expect("frame");
    let manifest = ScanManifest {
        version: MANIFEST_VERSION,
        id: "20261210-010910-aaaa".into(),
        device_id: "0123456789abcdef".into(),
        created: "2026-12-10T01:09:10Z".into(),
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
            captured: "2026-12-10T01:09:11Z".into(),
            settle_ms: 1000,
            unstable: false,
            masks: Vec::new(),
            pulse: None,
            measured_shift: None,
        }],
        stitch,
        parked: None,
        origin: None,
    };
    std::fs::write(
        tmp.path().join(MANIFEST_FILE),
        manifest.to_json().expect("json"),
    )
    .expect("manifest");
    tmp
}

pub(super) fn good_scan() -> tempfile::TempDir {
    scan(Some(stitched(StitchStatus::Ok, 800.0)))
}

pub(super) fn detector(answer: Result<Vec<Detection>, PrivacyError>) -> SharedDetector {
    Arc::new(Mutex::new(Some(
        Box::new(Stub(answer)) as Box<dyn MaskDetector>
    )))
}

pub(super) fn live(w: u32, h: u32) -> RgbImage {
    RgbImage::from_pixel(w, h, image::Rgb(RED))
}

pub(super) fn names(dir: &Path) -> Vec<String> {
    let mut found: Vec<String> = std::fs::read_dir(dir)
        .expect("list")
        .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
        .collect();
    found.sort();
    found
}

/// What a clean scan folder holds, so any leftover shows up as a difference.
pub(super) fn clean() -> Vec<String> {
    vec!["frames".into(), MANIFEST_FILE.into()]
}

/// Runs the check with a fake helper that answers `answer`. Returns the outcome, how often the
/// helper was asked and the size of the picture it found in the folder.
pub(super) async fn run(
    dir: &Path,
    det: &SharedDetector,
    frame: impl Into<Option<RgbImage>>,
    answer: Result<Located, StitchError>,
) -> (Outcome, usize, Option<(u32, u32)>) {
    let calls = AtomicUsize::new(0);
    let size = Mutex::new(None);
    let out = locate_with(dir, det, frame.into(), (), |name| {
        let (calls, size) = (&calls, &size);
        async move {
            calls.fetch_add(1, Ordering::SeqCst);
            *lock(size) = image::image_dimensions(dir.join(name)).ok();
            answer
        }
    })
    .await;
    let seen = *lock(&size);
    (out, calls.load(Ordering::SeqCst), seen)
}
