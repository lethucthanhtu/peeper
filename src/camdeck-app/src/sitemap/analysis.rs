//! What the analysis of one camera's stills found, before the cameras are placed.

use camdeck_geo::Estimate;
use camdeck_sitemap::CameraKey;

use super::default_estimate;

/// Mounting height assumed when no person or pole gave a measurement, metres.
pub const DEFAULT_HEIGHT_M: f32 = 3.0;
/// Downward pitch assumed when no vertical lines gave a measurement, degrees.
pub const DEFAULT_TILT_DEG: f32 = 30.0;
/// Horizontal field of view assumed when the lens is unknown, degrees.
pub const DEFAULT_HFOV_DEG: f32 = 90.0;

/// The per-camera result of Analyse: how the camera is mounted and how wide it sees.
#[derive(Clone, Debug, PartialEq)]
pub struct CameraAnalysis {
    /// The canonical camera.
    pub cam: CameraKey,
    /// Height above the ground, metres.
    pub height_m: Estimate<f32>,
    /// Downward pitch from horizontal, degrees.
    pub tilt_deg: Estimate<f32>,
    /// Horizontal field of view, degrees.
    pub hfov_deg: Estimate<f32>,
}

impl CameraAnalysis {
    /// A camera nothing could be measured for: every value is a wide default, so the map shows
    /// it as Rough until the owner confirms or a better measurement arrives.
    pub fn unmeasured(cam: CameraKey) -> Self {
        Self {
            cam,
            height_m: default_estimate(DEFAULT_HEIGHT_M, 1.5),
            tilt_deg: default_estimate(DEFAULT_TILT_DEG, 15.0),
            hfov_deg: default_estimate(DEFAULT_HFOV_DEG, 20.0),
        }
    }
}
