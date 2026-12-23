//! Helpers that turn the fake camera into scan folders the stitcher can read.

use std::path::Path;
use std::time::Duration;

use camdeck_core::traits::PtzVelocity;
use image::RgbImage;

use super::FakePtzCamera;
use crate::manifest::{
    Anchor, Exclusions, FrameRecord, MANIFEST_VERSION, Outcome, Pulse, ScanManifest, ScanMode,
};

/// Why a synthetic scan could not be written.
#[derive(Debug, thiserror::Error)]
pub enum WriteError {
    #[error("cannot write the scan folder: {0}")]
    Io(#[from] std::io::Error),
    #[error("cannot encode a frame: {0}")]
    Image(#[from] image::ImageError),
    #[error("cannot write the manifest: {0}")]
    Manifest(#[from] crate::manifest::ManifestError),
}

/// Takes `count` frames while sweeping right: a frame, then a pan pulse of `pulse` at `speed`,
/// repeated. Returns the frames and the pulse sent before each one (none before the first).
pub fn sweep_right(
    cam: &FakePtzCamera,
    count: usize,
    speed: f32,
    pulse: Duration,
) -> Vec<(RgbImage, Option<Pulse>)> {
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let sent = (i > 0).then(|| {
            cam.pulse(
                PtzVelocity {
                    pan: speed,
                    tilt: 0.0,
                    zoom: 0.0,
                },
                pulse,
            );
            Pulse {
                pan: speed,
                tilt: 0.0,
                millis: pulse.as_millis() as u32,
            }
        });
        out.push((cam.frame(), sent));
    }
    out
}

/// Encodes and decodes a JPEG, as the scan folder does to every frame.
pub fn jpeg_round_trip(img: &RgbImage, quality: u8) -> Result<RgbImage, image::ImageError> {
    Ok(image::load_from_memory_with_format(
        &crate::jpeg::encode(img, quality)?,
        image::ImageFormat::Jpeg,
    )?
    .to_rgb8())
}

/// Writes `frames/NN.jpg` and `scan.json` (a relative-mode manifest without a stitch section)
/// into `dir` and returns the manifest.
pub fn write_scan(
    dir: &Path,
    frames: &[(RgbImage, Option<Pulse>)],
    hfov_prior_deg: f64,
) -> Result<ScanManifest, WriteError> {
    std::fs::create_dir_all(dir.join("frames"))?;
    let mut records = Vec::with_capacity(frames.len());
    for (i, (img, pulse)) in frames.iter().enumerate() {
        let file = format!("frames/{i:02}.jpg");
        std::fs::write(dir.join(&file), crate::jpeg::encode(img, 90)?)?;
        let anchor = match pulse {
            None => Anchor::Preset(1),
            Some(p) => Anchor::Pulses {
                from: Box::new(Anchor::Preset(1)),
                list: vec![*p],
            },
        };
        records.push(FrameRecord {
            index: i as u32,
            file,
            anchor,
            captured: "2026-12-05T10:15:00Z".into(),
            settle_ms: 1500,
            unstable: false,
            masks: Vec::new(),
            pulse: *pulse,
            measured_shift: None,
        });
    }
    let manifest = ScanManifest {
        version: MANIFEST_VERSION,
        id: "20261205-101500-TEST".into(),
        device_id: "synthetic".into(),
        created: "2026-12-05T10:15:00Z".into(),
        mode: ScanMode::Relative,
        outcome: Outcome::Done,
        abort_reason: None,
        hfov_prior_deg,
        home_preset: Some(1),
        exclusions: Exclusions::default(),
        frames: records,
        stitch: None,
        parked: Some(true),
        origin: None,
    };
    std::fs::write(dir.join("scan.json"), manifest.to_json()?)?;
    Ok(manifest)
}
