//! Saves one scan frame: search, fill, then write (ADR-0046 section 6).
//!
//! Masking always comes first and any failure in it drops the frame, so a frame that was not
//! searched never reaches the disk.

use std::time::Instant;

use camdeck_pano::manifest::FrameRecord;
use image::RgbImage;
use time::OffsetDateTime;

use super::mask::mask_frame;
use super::store::ScanFolder;
use crate::detect::privacy::{DEADLINE, MaskDetector, PrivacyError};
use crate::state::scan::{FrameMeta, SaveFailure};

/// The disk folder and the mask model of the running scan.
#[derive(Default)]
pub(super) struct Work {
    /// The scan folder; `None` when it could not be made.
    pub folder: Option<ScanFolder>,
    /// The mask model, loaded on the first save.
    pub detector: Option<Box<dyn MaskDetector>>,
}

/// Masks `frame` and writes it. `load` brings the mask model when none is loaded yet.
pub(super) fn save(
    work: &mut Work,
    load: impl FnOnce() -> Result<Box<dyn MaskDetector>, PrivacyError>,
    meta: &FrameMeta,
    mut frame: RgbImage,
) -> Result<FrameRecord, SaveFailure> {
    let detector = match &mut work.detector {
        Some(d) => d,
        slot => slot.insert(load().map_err(|e| privacy_failed(&e))?),
    };
    let masks = mask_frame(detector.as_mut(), &mut frame, Instant::now() + DEADLINE)
        .map_err(|e| privacy_failed(&e))?;
    let folder = work.folder.as_mut().ok_or(SaveFailure::Storage)?;
    folder
        .save_frame(meta, &frame, masks, OffsetDateTime::now_utc())
        .map_err(|e| {
            tracing::warn!(kind = %e.kind(), "scan frame not saved");
            SaveFailure::Storage
        })
}

fn privacy_failed(e: &PrivacyError) -> SaveFailure {
    tracing::warn!(error = %e, "scan frame dropped");
    SaveFailure::Privacy
}

#[cfg(test)]
#[path = "save_tests.rs"]
mod tests;
