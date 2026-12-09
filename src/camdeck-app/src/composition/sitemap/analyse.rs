//! Analyse: what one camera's stills say about how it is mounted (spec 9.1).
//!
//! The geometry is the real `camdeck_geo::calib` code. What it needs, though, is evidence from the
//! pictures: straight vertical segments (poles, door frames) and foot/head pairs of standing
//! people. The app has no detector that produces them for still frames yet, so the production
//! [`NoEvidence`] returns none, and Analyse falls back to wide default values that the map shows
//! as Rough. Plugging a detector in means implementing [`Evidence`]; nothing else changes.

use camdeck_geo::calib::{Segment, height_from_people, tilt_roll_from_lines};
use camdeck_geo::{Method, PinholeCamera};
use camdeck_sitemap::CameraKey;

use crate::sitemap::{CameraAnalysis, measured};

/// Horizontal field of view assumed for an unknown lens, degrees.
const DEFAULT_HFOV_DEG: f32 = 90.0;

/// What the pictures of one camera show.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Findings {
    /// Segments of vertical structures, in pixels.
    pub lines: Vec<Segment>,
    /// `(foot, head)` pixel pairs of standing people.
    pub people: Vec<([f32; 2], [f32; 2])>,
}

/// Finds lines and people in a picture.
pub trait Evidence: Send + Sync {
    /// Findings in one decoded JPEG of `size` (width, height) pixels.
    fn find(&self, jpeg: &[u8], size: (u32, u32)) -> Findings;
}

/// The production evidence: nothing is detected (placeholder, see the module docs).
pub struct NoEvidence;

impl Evidence for NoEvidence {
    fn find(&self, _jpeg: &[u8], _size: (u32, u32)) -> Findings {
        Findings::default()
    }
}

/// Image size of the first still that decodes, or `None` when none does.
fn size_of(stills: &[Vec<u8>]) -> Option<(u32, u32)> {
    stills.iter().find_map(|s| {
        image::ImageReader::new(std::io::Cursor::new(s))
            .with_guessed_format()
            .ok()?
            .into_dimensions()
            .ok()
            .filter(|(w, h)| *w > 0 && *h > 0)
    })
}

/// The pinhole camera for a picture of `size` with the default lens and tilt.
fn pinhole(size: (u32, u32), analysis: &CameraAnalysis) -> Option<PinholeCamera> {
    let (w, h) = (size.0 as f32, size.1 as f32);
    let half = (DEFAULT_HFOV_DEG.to_radians() / 2.0).tan();
    PinholeCamera::new(
        w / 2.0 / half,
        [w / 2.0, h / 2.0],
        [0.0, 0.0],
        analysis.height_m.value,
        analysis.tilt_deg.value.to_radians(),
        0.0,
    )
    .ok()
}

/// Mounting of `cam` from its `stills`. `None` when no still is a picture, so there is no ground
/// to find.
pub fn analyse(
    cam: &CameraKey,
    stills: &[Vec<u8>],
    evidence: &dyn Evidence,
) -> Option<CameraAnalysis> {
    let size = size_of(stills)?;
    let mut found = Findings::default();
    for still in stills {
        let f = evidence.find(still, size);
        found.lines.extend(f.lines);
        found.people.extend(f.people);
    }
    let mut out = CameraAnalysis::unmeasured(cam.clone());
    let Some(base) = pinhole(size, &out) else {
        return Some(out);
    };
    if let Some((tilt, _roll)) = tilt_roll_from_lines(&found.lines, &base) {
        let deg = 180.0 / std::f32::consts::PI;
        out.tilt_deg = measured(
            tilt.value * deg,
            tilt.cov * deg * deg,
            Method::VanishingPoint,
        );
    }
    let Some(tilted) = pinhole(size, &out) else {
        return Some(out);
    };
    if let Some(h) = height_from_people(&tilted, &found.people) {
        out.height_m = measured(h.value, h.cov, Method::PersonHeight);
    }
    Some(out)
}
