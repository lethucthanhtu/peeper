//! Places one live picture on a finished scan, without any running scan around it (ADR-0046
//! section 6, ADR-0078 section 4).
//!
//! [`locate_live`] masks people and vehicles in the picture first, then writes it under one
//! fixed name in the scan folder because the helper only reads files inside it, asks the
//! helper where it looks and deletes it again, whichever way the call ends. Nothing is
//! written unless the mask search finished.
//!
//! The fixed name sits in the folder's root, outside `frames/` and not in the manifest, so
//! retention and the stitcher never take it for a scan frame, also when a crash leaves it.

use std::future::Future;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use camdeck_config::atomic::write_atomic;
use camdeck_core::ids::DeviceId;
use camdeck_core::sync::lock;
use camdeck_pano::manifest::{ScanManifest, StitchStatus};
use camdeck_pano::protocol::FailReason;
use image::imageops::{FilterType, resize};
use image::{ImageReader, RgbImage};

use super::locate::{Located, locate};
use super::mask::mask_frame;
use super::stitch::{StitchError, helper_path};
use super::store::{StoreError, device_ref, encode_jpeg, read_manifest};
use crate::detect::privacy::{DEADLINE, MaskDetector};

/// The mask model shared with the running scans; `None` when it could not be loaded.
pub(crate) type SharedDetector = Arc<Mutex<Option<Box<dyn MaskDetector>>>>;

/// Fewer inliers than this and the answer is not trusted.
pub(crate) const MIN_INLIERS: u32 = 25;
/// The file the picture is written to, in the scan folder's root.
pub(super) const LIVE_FRAME: &str = "live_check.jpg";
/// How far the picture's width-to-height ratio may differ from the stored frames', as a share.
const ASPECT_TOLERANCE: f64 = 0.01;

/// How a live picture fared.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Outcome {
    /// The picture was placed on the scan.
    Located(Located),
    /// It was not.
    NotLocated(Reason),
}

/// Why a picture was not placed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reason {
    /// The picture shares too little with the scan. A later picture may do better.
    NoMatch,
    /// There was no picture to place.
    NoFrame,
    /// The helper did not answer in time.
    TimeLimit,
    /// The scan has no usable stitch or focal length.
    NoStitch,
    /// The scan folder or its stored frames cannot be read.
    FolderMissing,
    /// The picture's shape does not fit the stored frames.
    SizeMismatch,
    /// The picture could not be searched for people and vehicles, so it was not written.
    Masking,
    /// The helper is missing or broke, or a file could not be written.
    Helper,
    /// The work on the picture panicked. That says nothing about the scan.
    Crashed,
}

impl Reason {
    /// Whether asking again for the same scan cannot help.
    pub(crate) fn is_permanent(self) -> bool {
        !matches!(
            self,
            Self::NoMatch | Self::NoFrame | Self::TimeLimit | Self::Crashed
        )
    }
}

/// The helper to run and the folder it works in.
pub(crate) struct Helper {
    /// The helper's executable.
    pub exe: PathBuf,
    /// The app's data folder, which the helper gets as its working folder.
    pub data_dir: PathBuf,
}

impl Helper {
    /// The helper installed next to the running app, or `None` when it is missing.
    pub(in crate::composition) fn installed(data_dir: PathBuf) -> Option<Self> {
        let exe = helper_path().ok()?;
        Some(Self { exe, data_dir })
    }
}

/// The manifest in the scan folder `dir`, if that is a scan of `device`.
pub(in crate::composition) fn manifest_of(dir: &Path, device: &DeviceId) -> Option<ScanManifest> {
    let manifest = read_manifest(dir).ok()?;
    (manifest.device_id == device_ref(device)).then_some(manifest)
}

/// Places `frame`, a fresh picture or `None` when none came, on the stitched scan in
/// `scan_dir`. The picture written for the helper is deleted by the time the call ends, also
/// when the future is dropped. Ask for one picture at a time per scan folder: the file has a
/// fixed name.
pub(crate) async fn locate_live(
    helper: &Helper,
    scan_dir: &Path,
    detector: &SharedDetector,
    frame: Option<RgbImage>,
) -> Outcome {
    locate_in_turn(helper, scan_dir, detector, frame, ()).await
}

/// [`locate_live`] for a caller that may drop the future and ask again. It lets go of `turn`
/// only once the picture is deleted: a dropped future can leave work on a blocking thread, and
/// that work must not delete the next caller's picture.
pub(in crate::composition) async fn locate_in_turn(
    helper: &Helper,
    scan_dir: &Path,
    detector: &SharedDetector,
    frame: Option<RgbImage>,
    turn: impl Send + 'static,
) -> Outcome {
    locate_with(scan_dir, detector, frame, turn, |name| async move {
        locate(&helper.exe, &helper.data_dir, scan_dir, &name).await
    })
    .await
}

/// [`locate_in_turn`] with the helper replaced by `locator`, which gets the file's name
/// relative to `scan_dir`.
async fn locate_with<T, F, Fut>(
    scan_dir: &Path,
    detector: &SharedDetector,
    frame: Option<RgbImage>,
    turn: T,
    locator: F,
) -> Outcome
where
    T: Send + 'static,
    F: FnOnce(String) -> Fut,
    Fut: Future<Output = Result<Located, StitchError>>,
{
    let (dir, detector) = (scan_dir.to_owned(), Arc::clone(detector));
    // The guard is made inside the blocking task, so a write that is still running when this
    // future is dropped is cleaned up by the task itself.
    // The file comes first in the pair, so it is deleted before the turn is let go.
    let prepared =
        tokio::task::spawn_blocking(move || (prepare(&dir, &detector, frame), turn)).await;
    // Matched by reference, so the file and the turn live until the helper has answered.
    let outcome = match &prepared {
        Ok((Ok(_), _)) => outcome_of(locator(LIVE_FRAME.to_owned()).await),
        Ok((Err(reason), _)) => Outcome::NotLocated(*reason),
        Err(_) => Outcome::NotLocated(Reason::Crashed),
    };
    drop(prepared);
    if let Outcome::NotLocated(reason) = outcome {
        tracing::debug!(
            ?reason,
            permanent = reason.is_permanent(),
            "live picture not placed"
        );
    }
    outcome
}

/// What the helper's answer means.
fn outcome_of(answer: Result<Located, StitchError>) -> Outcome {
    match answer {
        Ok(l) if l.inliers >= MIN_INLIERS && l.yaw.is_finite() && l.pitch.is_finite() => {
            Outcome::Located(l)
        }
        Ok(_) | Err(StitchError::Failed(FailReason::NoMatch)) => {
            Outcome::NotLocated(Reason::NoMatch)
        }
        Err(StitchError::Timeout | StitchError::Failed(FailReason::Timeout)) => {
            Outcome::NotLocated(Reason::TimeLimit)
        }
        Err(_) => Outcome::NotLocated(Reason::Helper),
    }
}

/// The written picture; deleted when dropped.
struct LiveFile(PathBuf);

impl Drop for LiveFile {
    fn drop(&mut self) {
        if let Err(e) = std::fs::remove_file(&self.0)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!(kind = %e.kind(), "live picture not deleted");
        }
    }
}

/// Checks the scan, fits and masks `frame` and writes it. The file is deleted when the
/// returned guard is dropped.
fn prepare(
    dir: &Path,
    detector: &SharedDetector,
    frame: Option<RgbImage>,
) -> Result<LiveFile, Reason> {
    // Made first, so a file that a crash left is deleted on every way out.
    let file = LiveFile(dir.join(LIVE_FRAME));
    let frame = frame.ok_or(Reason::NoFrame)?;
    let mut frame = fit(frame, stored_size(dir)?)?;
    mask(detector, &mut frame)?;
    let jpeg = encode_jpeg(&frame).map_err(|_| Reason::Helper)?;
    write_atomic(&file.0, &jpeg).map_err(|_| Reason::Helper)?;
    Ok(file)
}

/// The pixel size of the scan's stored frames, once the scan is known to be usable.
fn stored_size(dir: &Path) -> Result<(u32, u32), Reason> {
    let manifest = read_manifest(dir).map_err(|e| match e {
        StoreError::Io(_) => Reason::FolderMissing,
        _ => Reason::NoStitch,
    })?;
    let stitch = manifest
        .stitch
        .filter(|s| s.status == StitchStatus::Ok && s.focal_px.is_finite() && s.focal_px > 0.0)
        .ok_or(Reason::NoStitch)?;
    let first = stitch.poses.first().ok_or(Reason::NoStitch)?;
    let record = manifest
        .frames
        .iter()
        .find(|f| f.index == first.index)
        .ok_or(Reason::NoStitch)?;
    if !Path::new(&record.file)
        .components()
        .all(|c| matches!(c, Component::Normal(_)))
    {
        return Err(Reason::FolderMissing);
    }
    ImageReader::open(dir.join(&record.file))
        .and_then(|r| r.with_guessed_format())
        .map_err(|_| Reason::FolderMissing)?
        .into_dimensions()
        .map_err(|_| Reason::FolderMissing)
}

/// `frame` at the stored size: as it is, resized when only the size differs, refused when the
/// shape differs.
fn fit(frame: RgbImage, (width, height): (u32, u32)) -> Result<RgbImage, Reason> {
    if frame.dimensions() == (width, height) {
        return Ok(frame);
    }
    if [frame.width(), frame.height(), width, height].contains(&0) {
        return Err(Reason::SizeMismatch);
    }
    let ratio = |w: u32, h: u32| f64::from(w) / f64::from(h);
    let live = ratio(frame.width(), frame.height());
    if (live / ratio(width, height) - 1.0).abs() > ASPECT_TOLERANCE {
        return Err(Reason::SizeMismatch);
    }
    Ok(resize(&frame, width, height, FilterType::Triangle))
}

/// Fills people and vehicles in `frame`; fails when there is no model or the search fails.
fn mask(detector: &SharedDetector, frame: &mut RgbImage) -> Result<(), Reason> {
    let mut slot = lock(detector);
    let detector = slot.as_mut().ok_or(Reason::Masking)?;
    mask_frame(detector.as_mut(), frame, Instant::now() + DEADLINE)
        .map(|_| ())
        .map_err(|_| Reason::Masking)
}

#[cfg(test)]
#[path = "check_tests.rs"]
mod tests;
