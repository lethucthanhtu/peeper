//! The folder of one scan on disk: `<scans>\<id>\scan.json` and `frames\NN.jpg`
//! (ADR-0046 section 6).
//!
//! Every file is written whole through a temporary file and a rename, so a crash leaves the
//! previous version. The manifest is written first with the outcome "aborted, interrupted"
//! and rewritten after each frame, so a folder left by a crash says what it is.

use std::path::{Path, PathBuf};

use camdeck_config::atomic::write_atomic;
use camdeck_core::ids::DeviceId;
use camdeck_pano::manifest::{
    Exclusions, FrameRecord, MANIFEST_FILE, MANIFEST_VERSION, ManifestError, MaskBox, Outcome,
    ScanManifest, ScanMode, StartOrigin,
};
use image::{ExtendedColorType, ImageEncoder, RgbImage};
use sha2::{Digest, Sha256};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::state::scan::{FrameMeta, ScanReport};

/// JPEG quality of saved frames.
const QUALITY: u8 = 90;
/// What a folder whose scan never reached its end says about itself.
const INTERRUPTED: &str = "interrupted";

/// The manifest in the scan folder `dir`, as it is on the disk.
pub(super) fn read_manifest(dir: &Path) -> Result<ScanManifest, StoreError> {
    let text = std::fs::read_to_string(dir.join(MANIFEST_FILE))?;
    Ok(ScanManifest::from_json(&text)?)
}

/// `frame` as the JPEG a scan folder holds.
pub(super) fn encode_jpeg(frame: &RgbImage) -> Result<Vec<u8>, image::ImageError> {
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, QUALITY).write_image(
        frame.as_raw(),
        frame.width(),
        frame.height(),
        ExtendedColorType::Rgb8,
    )?;
    Ok(jpeg)
}

/// Why the scan folder could not be written.
#[derive(Debug, thiserror::Error)]
pub(super) enum StoreError {
    /// A file or folder could not be written.
    #[error("could not write the scan: {0}")]
    Io(#[from] std::io::Error),
    /// The frame could not be encoded.
    #[error("could not encode the frame: {0}")]
    Encode(#[from] image::ImageError),
    /// The manifest could not be serialised.
    #[error(transparent)]
    Manifest(#[from] ManifestError),
    /// A time could not be formatted.
    #[error("could not format the time: {0}")]
    Time(#[from] time::error::Format),
}

impl StoreError {
    /// What went wrong, without the text the error carries (which can hold the data folder's
    /// path), so it is safe to log.
    pub(super) fn kind(&self) -> String {
        match self {
            Self::Io(e) => e.kind().to_string(),
            Self::Encode(_) => "encode".to_owned(),
            Self::Manifest(_) => "manifest".to_owned(),
            Self::Time(_) => "time".to_owned(),
        }
    }
}

/// What a scan records about itself when it begins.
pub(super) struct ScanStart<'a> {
    /// The scanned camera.
    pub device: &'a DeviceId,
    /// The plan mode.
    pub mode: ScanMode,
    /// The home preset number.
    pub home_preset: u32,
    /// Field of view prior in degrees.
    pub hfov_prior_deg: f64,
    /// Who asked for the scan. Only the map's own scans are ever cleaned up.
    pub origin: StartOrigin,
}

/// One scan's folder and the manifest as last written.
pub(super) struct ScanFolder {
    dir: PathBuf,
    manifest: ScanManifest,
}

impl ScanFolder {
    /// Makes a new folder under `root` named after `now` and `noise`, and writes the first
    /// manifest.
    pub fn create(
        root: &Path,
        start: &ScanStart<'_>,
        now: OffsetDateTime,
        noise: [u8; 3],
    ) -> Result<Self, StoreError> {
        let id = scan_id(now, noise)?;
        let dir = root.join(&id);
        std::fs::create_dir_all(dir.join("frames"))?;
        let manifest = ScanManifest {
            version: MANIFEST_VERSION,
            id,
            device_id: device_ref(start.device),
            created: now.to_offset(time::UtcOffset::UTC).format(&Rfc3339)?,
            mode: start.mode,
            outcome: Outcome::Aborted,
            abort_reason: Some(INTERRUPTED.into()),
            hfov_prior_deg: start.hfov_prior_deg,
            home_preset: Some(start.home_preset),
            exclusions: Exclusions::default(),
            frames: Vec::new(),
            stitch: None,
            parked: None,
            origin: Some(start.origin),
        };
        let folder = Self { dir, manifest };
        folder.write_manifest()?;
        Ok(folder)
    }

    /// The folder path.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The manifest as last written.
    pub fn manifest(&self) -> &ScanManifest {
        &self.manifest
    }

    /// Writes an already masked `frame` as `frames/NN.jpg` and records it in the manifest.
    pub fn save_frame(
        &mut self,
        meta: &FrameMeta,
        frame: &RgbImage,
        masks: Vec<MaskBox>,
        captured: OffsetDateTime,
    ) -> Result<FrameRecord, StoreError> {
        let file = format!("frames/{:02}.jpg", meta.index);
        write_atomic(&self.dir.join(&file), &encode_jpeg(frame)?)?;
        let record = FrameRecord {
            index: meta.index,
            file,
            anchor: meta.anchor.clone(),
            captured: captured.to_offset(time::UtcOffset::UTC).format(&Rfc3339)?,
            settle_ms: meta.settle_ms,
            unstable: meta.unstable,
            masks,
            pulse: meta.pulse,
            measured_shift: meta.measured_shift,
        };
        self.manifest.frames.retain(|f| f.index != meta.index);
        self.manifest.frames.push(record.clone());
        self.write_manifest()?;
        Ok(record)
    }

    /// Writes the final manifest from the scan's report.
    pub fn finish(&mut self, report: &ScanReport) -> Result<(), StoreError> {
        let m = &mut self.manifest;
        m.outcome = report.outcome;
        m.abort_reason = report.abort_reason.map(|r| r.code().to_owned());
        m.frames.clone_from(&report.frames);
        m.exclusions.skipped_steps.clone_from(&report.skipped_steps);
        m.stitch.clone_from(&report.stitch);
        m.parked = report.parked;
        self.write_manifest()
    }

    fn write_manifest(&self) -> Result<(), StoreError> {
        let json = self.manifest.to_json()?;
        write_atomic(&self.dir.join(MANIFEST_FILE), json.as_bytes())?;
        Ok(())
    }
}

/// `YYYYMMDD-HHMMSS-xxxx`: the UTC start time and four lowercase base32 characters from
/// `noise`, so two scans in the same second get different folders.
pub(super) fn scan_id(now: OffsetDateTime, noise: [u8; 3]) -> Result<String, StoreError> {
    const ALPHABET: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";
    let fmt = time::macros::format_description!("[year][month][day]-[hour][minute][second]");
    let stamp = now.to_offset(time::UtcOffset::UTC).format(&fmt)?;
    let bits = u32::from_be_bytes([0, noise[0], noise[1], noise[2]]) >> 4;
    let tail: String = (0..4)
        .rev()
        .map(|i| char::from(ALPHABET[((bits >> (i * 5)) & 31) as usize]))
        .collect();
    Ok(format!("{stamp}-{tail}"))
}

/// The camera as the manifest names it: a hash of the app's id, never the id itself, which
/// may hold a vendor serial number.
pub(super) fn device_ref(device: &DeviceId) -> String {
    let mut h = Sha256::new();
    h.update(b"camdeck-scan-device\0");
    h.update(device.as_str().as_bytes());
    hex::encode(&h.finalize()[..8])
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;
