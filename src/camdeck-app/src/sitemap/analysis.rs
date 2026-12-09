//! What the analysis of one camera's stills found, before the cameras are placed.

use camdeck_geo::{Estimate, PinholeCamera};
use camdeck_sitemap::CameraKey;

use super::default_estimate;

/// Mounting height assumed when no person or pole gave a measurement, metres.
pub const DEFAULT_HEIGHT_M: f32 = 3.0;
/// Downward pitch assumed when no vertical lines gave a measurement, degrees.
pub const DEFAULT_TILT_DEG: f32 = 30.0;
/// Horizontal field of view assumed when the lens is unknown, degrees.
pub const DEFAULT_HFOV_DEG: f32 = 90.0;

/// A still in which the camera saw exactly one standing person: where their feet were. The number
/// of the still lines the sightings of two cameras up, because all cameras take still `n` at the
/// same time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sighting {
    /// Number of the still, from 0.
    pub still: u8,
    /// Foot point in pixels.
    pub foot: [f32; 2],
}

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
    /// Rotation about the optical axis, degrees (0 when no vertical lines gave one).
    pub roll_deg: f32,
    /// Size of the stills in pixels, `(0, 0)` when unknown.
    pub size: (u32, u32),
    /// The stills with exactly one person in them; the evidence for placing cameras next to
    /// each other (see `pairs`).
    pub lone: Vec<Sighting>,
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
            roll_deg: 0.0,
            size: (0, 0),
            lone: Vec::new(),
        }
    }

    /// The camera as a pinhole model, or `None` when the picture size is unknown or a value is
    /// not usable.
    pub fn pinhole(&self) -> Option<PinholeCamera> {
        let (w, h) = (self.size.0 as f32, self.size.1 as f32);
        if w <= 0.0 || h <= 0.0 {
            return None;
        }
        let half = (self.hfov_deg.value.to_radians() / 2.0).tan();
        PinholeCamera::new(
            w / 2.0 / half,
            [w / 2.0, h / 2.0],
            [0.0, 0.0],
            self.height_m.value,
            self.tilt_deg.value.to_radians(),
            self.roll_deg.to_radians(),
        )
        .ok()
    }
}
