//! The scan manifest, `scan.json` version 1 (ADR-0046 section 6).
//!
//! The app writes it while it captures frames, the stitcher adds the `stitch` section, and the
//! viewer reads both. Unknown fields are ignored on read, so a newer writer can add fields
//! without breaking an older reader; an unknown `version` is refused.

use serde::{Deserialize, Serialize};

mod types;

pub use types::{
    Anchor, AngleRect, Exclusions, FramePose, FrameRecord, MaskBox, MaskClass, Outcome, Pulse,
    ScanMode, ShiftPx, StartOrigin, StitchResult, StitchStatus,
};

/// File name of the manifest inside a scan folder.
pub const MANIFEST_FILE: &str = "scan.json";

/// The only manifest version this crate reads and writes.
pub const MANIFEST_VERSION: u32 = 1;

/// Why a manifest could not be read.
#[derive(Debug, thiserror::Error)]
pub enum ManifestError {
    /// The text is not valid JSON for a manifest.
    #[error("scan manifest is not valid: {0}")]
    Invalid(#[from] serde_json::Error),
    /// The manifest was written by a version this build does not know.
    #[error(
        "scan manifest version {found} is not supported (this build reads version {MANIFEST_VERSION})"
    )]
    UnsupportedVersion { found: u32 },
}

/// One scan of one PTZ camera: how it was planned, the frames taken and, after stitching, where
/// each frame sits on the panorama.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScanManifest {
    /// Always [`MANIFEST_VERSION`].
    pub version: u32,
    /// Scan id, also the folder name. Holds no device serial, address or name.
    pub id: String,
    /// The CamDeck config id of the device (a hash when that id equals a vendor serial).
    pub device_id: String,
    /// Creation time, RFC 3339 UTC.
    pub created: String,
    pub mode: ScanMode,
    pub outcome: Outcome,
    /// Why the scan ended early, when `outcome` is not `done`.
    #[serde(default)]
    pub abort_reason: Option<String>,
    /// Horizontal field of view at the widest zoom, degrees. The stitcher's focal length prior.
    pub hfov_prior_deg: f64,
    #[serde(default)]
    pub home_preset: Option<u32>,
    #[serde(default)]
    pub exclusions: Exclusions,
    pub frames: Vec<FrameRecord>,
    /// Present once the stitcher has run.
    #[serde(default)]
    pub stitch: Option<StitchResult>,
    /// Whether the camera was back at its home preset when the scan ended: `true` when a picture
    /// showed it there, `false` when the park command failed or a picture showed another place,
    /// absent when nothing proved either. In older manifests `true` is only the camera's answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parked: Option<bool>,
    /// What started the scan. Absent in manifests written before this field existed and when the
    /// writer did not say; readers treat absent as the user's own scan, so it has no default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<StartOrigin>,
}

impl ScanManifest {
    /// Parses a manifest, refusing any version other than [`MANIFEST_VERSION`].
    ///
    /// The version is checked before the rest is read, so a future format that changes the
    /// shape of other fields still reports `UnsupportedVersion` and not a parse error.
    pub fn from_json(text: &str) -> Result<Self, ManifestError> {
        #[derive(Deserialize)]
        struct Probe {
            version: u32,
        }
        let probe: Probe = serde_json::from_str(text)?;
        if probe.version != MANIFEST_VERSION {
            return Err(ManifestError::UnsupportedVersion {
                found: probe.version,
            });
        }
        Ok(serde_json::from_str(text)?)
    }

    /// The manifest as pretty JSON.
    pub fn to_json(&self) -> Result<String, ManifestError> {
        Ok(serde_json::to_string_pretty(self)?)
    }
}

#[cfg(test)]
mod tests;
