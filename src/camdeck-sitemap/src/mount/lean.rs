//! How far each signal leans the guess, in log-odds: positive is outdoors, negative indoors.
//!
//! A lean of `L` alone gives a confidence of `tanh(L / 2)`; the 3D view asks below 0.5, which is
//! a lean of about 1.1. The weights are set so a clear signal settles the camera alone but is not
//! sure alone (it takes two agreeing signals to pass 0.88, a lean of about 2.9), and two clear
//! signals that disagree leave it unsure. The accuracy test measures this against cameras that
//! break the model, where a single signal is wrong more often than a clean world suggests.

use camdeck_geo::Estimate;

use super::{Sketch, SketchCue};
use crate::model::Spatial;

/// Lean of a camera well inside a sure building footprint.
pub(super) const INSIDE_MAX: f32 = 2.4;
/// Lean of a camera well outside every sure building footprint. Weaker than inside: a footprint
/// the build found may miss part of the house.
pub(super) const OUTSIDE_MAX: f32 = 1.6;
/// The camera position counts as at least this uncertain, metres (one sigma).
const MIN_SIGMA_M: f32 = 0.25;
/// Below this share of sky the pictures say nothing: a strip of window or a bright wall.
pub(super) const SKY_MIN: f32 = 0.05;
/// From this share of sky on, the pictures lean fully outdoors.
pub(super) const SKY_FULL: f32 = 0.3;
/// Lean of pictures full of sky. A window can show sky too, so it is not certain.
pub(super) const SKY_MAX: f32 = 1.6;
/// Lean of a camera the owner put outside its area on the sketch: almost an answer.
pub(super) const SKETCH_OUTSIDE: f32 = 2.0;
/// Lean of a camera the owner put inside its area: an area may be a yard, so it is weak.
pub(super) const SKETCH_INSIDE: f32 = 1.0;

/// The lean of a position against the building footprints in effect. Inside a building leans
/// indoors, outside every one leans outdoors; how far depends on how sure the footprint is and on
/// how far the camera is from its outline, beyond both their uncertainties. No building: 0.
pub(super) fn position(spatial: &Spatial, xy: &Estimate<[f32; 2]>) -> f32 {
    let p = xy.value;
    let sigma = ((xy.cov[0][0].max(0.0) + xy.cov[1][1].max(0.0)) / 2.0)
        .sqrt()
        .max(MIN_SIGMA_M);
    let mut outside: Option<f32> = None;
    for building in spatial.structures_in_effect().filter(|s| s.is_closed()) {
        let Some(d) = building.distance_to(p) else {
            continue;
        };
        let clear = ((d - building.uncertainty_m) / (2.0 * sigma)).clamp(0.0, 1.0);
        let sure = clear * building.confidence.clamp(0.0, 1.0);
        if building.contains(p) {
            return -INSIDE_MAX * sure;
        }
        // Outdoors is only as sure as the nearest call: the least clear building decides.
        outside = Some(outside.map_or(sure, |o| o.min(sure)));
    }
    outside.map_or(0.0, |sure| OUTSIDE_MAX * sure)
}

/// The lean of the share of open sky in the pictures; nothing below [`SKY_MIN`].
pub(super) fn sky(share: Option<f32>) -> f32 {
    share.map_or(0.0, |s| {
        SKY_MAX * ((s - SKY_MIN) / (SKY_FULL - SKY_MIN)).clamp(0.0, 1.0)
    })
}

/// From this inside lean on, a position is a clear inside call: a little above the lean where
/// [`super::ASK_BELOW`] is met (about 1.1), so a position near that line is not capped.
const STRONG_INSIDE: f32 = 1.2;
/// Beside a strong inside position, sky leans at most this share of it the other way.
const SKY_BESIDE_INSIDE: f32 = 0.75;

/// The sky lean beside a position lean. Sky can be a window, so beside a strong inside position
/// it may weaken that call but never turn it outdoors: it is capped at [`SKY_BESIDE_INSIDE`] of
/// the position. Beside anything weaker it leans as [`sky`].
pub(super) fn sky_beside(position: f32, share: Option<f32>) -> f32 {
    let sky = sky(share);
    if position <= -STRONG_INSIDE {
        sky.min(-position * SKY_BESIDE_INSIDE)
    } else {
        sky
    }
}

/// The lean of the sketch placement. On the frame says nothing (a camera on the house wall can
/// face in or out), and so does a camera the app placed inside by itself.
pub(super) fn sketch(cue: SketchCue) -> f32 {
    match cue.placement {
        Sketch::Outside => SKETCH_OUTSIDE,
        Sketch::Inside if cue.by_owner => -SKETCH_INSIDE,
        Sketch::Inside | Sketch::OnWall => 0.0,
    }
}
