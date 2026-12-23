//! What the analysis of one camera's stills found, before the cameras are placed.

use camdeck_geo::{Estimate, PinholeCamera, Source};
use camdeck_sitemap::model::PanReach;
use camdeck_sitemap::{CameraKey, Hist};

use super::default_estimate;

/// Mounting height assumed when no person or pole gave a measurement, metres.
pub const DEFAULT_HEIGHT_M: f32 = 3.0;
/// Downward pitch assumed when no vertical lines gave a measurement, degrees.
pub const DEFAULT_TILT_DEG: f32 = 30.0;
/// Horizontal field of view assumed when the lens is unknown, degrees.
pub const DEFAULT_HFOV_DEG: f32 = 90.0;

/// Puts the field of view a scan of the camera measured (`reach`) in place of the assumed one.
/// Any other source is better, or the owner's word, and stays.
pub(super) fn fill_fov(hfov: &mut Estimate<f32>, reach: Option<&PanReach>) {
    if hfov.source == Source::Default
        && let Some(measured) = reach.and_then(|r| r.hfov_deg)
    {
        *hfov = measured;
    }
}

/// What a person looked like in one still: a colour histogram of their box.
///
/// Privacy: the look stays in RAM until the first draft is ready (then it is wiped, ADR-0067)
/// and is never written anywhere. It has no `Serialize`, and its `Debug` prints nothing of the
/// histogram. It is only ever made when the owner's appearance setting is on.
#[derive(Clone, PartialEq)]
pub struct Look(Hist);

impl Look {
    /// Wraps the histogram of one person's box.
    pub fn new(hist: Hist) -> Self {
        Self(hist)
    }

    /// The histogram, for the pairing.
    pub fn hist(&self) -> &Hist {
        &self.0
    }
}

impl std::fmt::Debug for Look {
    /// Redacted: the state and the messages of the app derive `Debug`, and a log line must never
    /// carry a histogram.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Look(..)")
    }
}

/// One person a camera saw in a still: where their feet were, and what they looked like. The
/// number of the still lines the sightings of two cameras up, because all cameras take still `n`
/// at the same time.
#[derive(Clone, Debug, PartialEq)]
pub struct Sighting {
    /// Number of the still, from 0.
    pub still: u8,
    /// Foot point in pixels.
    pub foot: [f32; 2],
    /// The person's look; `None` when appearance is off or no histogram could be taken.
    pub look: Option<Look>,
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
    /// Every person seen in every still, the evidence for placing cameras next to each other
    /// (see `pairs`). Several sightings of one still are the people of one moment.
    pub seen: Vec<Sighting>,
    /// Share, `0..=1`, of the top of the day stills that is open sky, a cue that the camera is
    /// outdoors; `None` when no still could say.
    pub sky: Option<f32>,
}

impl CameraAnalysis {
    /// A camera nothing could be measured for: every value is a wide default, so the map shows
    /// it as Low until the owner confirms or a better measurement arrives.
    pub fn unmeasured(cam: CameraKey) -> Self {
        Self {
            cam,
            height_m: default_estimate(DEFAULT_HEIGHT_M, 1.5),
            tilt_deg: default_estimate(DEFAULT_TILT_DEG, 15.0),
            hfov_deg: default_estimate(DEFAULT_HFOV_DEG, 20.0),
            roll_deg: 0.0,
            size: (0, 0),
            seen: Vec::new(),
            sky: None,
        }
    }

    /// True when a picture of the camera was decoded, so the analysis says where it looks.
    pub fn measured(&self) -> bool {
        self.size != (0, 0)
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
