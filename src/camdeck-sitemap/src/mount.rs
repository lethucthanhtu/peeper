//! Whether each camera is indoors or outdoors, guessed from the evidence at hand (ADR-0073), so
//! the 3D view asks the owner only about the cameras it cannot tell.
//!
//! Each signal leans the guess one way by a log-odds amount (see `lean`): the position against
//! the building footprints, open sky at the top of the day pictures, and where the owner put the
//! camera on the 2D sketch (ADR-0075). The leans add up, so signals that disagree cancel and the
//! confidence drops. The confidence is `|2p - 1|` for the probability `p` that the call is right:
//! 0 is a coin flip, 1 is certain.
//!
//! The build stores the guess from the position and the pictures in [`Spatial::mounts`] (see
//! [`fill`]). The sketch lives in the app's config and changes without a build, so the view adds
//! it on top (see [`with_sketch`]). An owner fact always wins and is never touched here.

use std::collections::BTreeMap;

use camdeck_geo::Estimate;
use serde_json::Map;

use crate::key::CameraKey;
use crate::model::{Mount, MountEstimate, PoseBasis, SiteFile, Spatial};

mod lean;

#[cfg(test)]
mod accuracy;
#[cfg(test)]
mod tests;

/// Where the owner put a camera on the 2D sketch, relative to its area's frame (ADR-0075).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sketch {
    /// Inside the area's frame.
    Inside,
    /// On the frame itself.
    OnWall,
    /// Outside the frame.
    Outside,
}

/// The sketch placement of one camera, and whether the owner put it there. A camera the app
/// placed by itself always sits inside its area, which says nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SketchCue {
    /// Where it is relative to its area.
    pub placement: Sketch,
    /// The owner dragged or nudged it there.
    pub by_owner: bool,
}

/// What the pictures of one camera say, from the build's analysis.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cues {
    /// Share, `0..=1`, of the top band of the day pictures that is open sky; `None` when no day
    /// picture was read.
    pub sky: Option<f32>,
}

/// A guess of how a camera is mounted.
#[derive(Clone, Debug, PartialEq)]
pub struct Guess {
    /// [`Mount::Indoor`], [`Mount::Outdoor`], or [`Mount::Unknown`] when nothing leans.
    pub mount: Mount,
    /// `|2p - 1|` for the probability `p` that `mount` is right, `0..=1`.
    pub confidence: f32,
}

/// The highest confidence a stored guess is read back at, so its lean stays finite.
const MAX_READ_CONFIDENCE: f32 = 0.999;

impl Guess {
    /// The guess for a summed log-odds `lean`: positive is outdoors, negative indoors.
    fn of(lean: f32) -> Self {
        let mount = if lean > 0.0 {
            Mount::Outdoor
        } else if lean < 0.0 {
            Mount::Indoor
        } else {
            Mount::Unknown
        };
        Self {
            mount,
            confidence: (lean.abs() / 2.0).tanh(),
        }
    }

    /// The log-odds lean back from the guess; 0 for a mount that is neither in nor out.
    fn lean(&self) -> f32 {
        let c = self.confidence.clamp(0.0, MAX_READ_CONFIDENCE);
        let odds = ((1.0 + c) / (1.0 - c)).ln();
        match self.mount {
            Mount::Outdoor => odds,
            Mount::Indoor => -odds,
            Mount::OnWall { .. } | Mount::Unknown => 0.0,
        }
    }
}

/// The guess from a camera's position `xy` against the buildings of `spatial`, and its `cues`.
pub fn guess(spatial: &Spatial, xy: &Estimate<[f32; 2]>, cues: Cues) -> Guess {
    Guess::of(lean::position(spatial, xy) + lean::sky(cues.sky))
}

/// The stored build guess with the sketch added; `None` when neither says anything. A stored
/// mount on a wall is kept as it is: it already names the structure.
pub fn with_sketch(stored: Option<&MountEstimate>, sketch: Option<SketchCue>) -> Option<Guess> {
    let stored = stored.map(|m| Guess {
        mount: m.mount.clone(),
        confidence: m.confidence,
    });
    if let Some(g) = stored.as_ref().filter(|g| g.mount.structure().is_some()) {
        return Some(g.clone());
    }
    let sketch = sketch.map(lean::sketch);
    if stored.is_none() && sketch.is_none() {
        return None;
    }
    Some(Guess::of(
        stored.map_or(0.0, |g| g.lean()) + sketch.unwrap_or(0.0),
    ))
}

/// Store the guess of every camera with `cues` (the cameras the build measured) in the spatial
/// section. A camera without cues keeps the estimate carried from the last build. Height and
/// tilt of a new estimate come from the camera's pose; an existing estimate keeps its own.
/// Owner facts are not touched: they win over the estimate when read.
pub fn fill(site: &mut SiteFile, cues: &BTreeMap<CameraKey, Cues>) {
    let Some(spatial) = site.spatial.as_mut() else {
        return;
    };
    // Views sort with `Home` first, so the first view of a camera is its home.
    let mut done: Vec<&CameraKey> = Vec::new();
    for (view, pose) in &site.cameras {
        let camera = &view.camera;
        let Some(cue) = cues.get(camera).filter(|_| !done.contains(&camera)) else {
            continue;
        };
        done.push(camera);
        let guess = guess(spatial, &pose.xy, *cue);
        if guess.mount == Mount::Unknown {
            spatial.mounts.remove(camera);
            continue;
        }
        let basis = PoseBasis::of(pose);
        let entry = spatial
            .mounts
            .entry(camera.clone())
            .or_insert_with(|| MountEstimate {
                height_m: pose.height_m,
                tilt_deg: pose.tilt_deg,
                mount: Mount::Unknown,
                confidence: 0.0,
                basis,
                extra: Map::new(),
            });
        entry.mount = guess.mount;
        entry.confidence = guess.confidence;
        entry.basis = basis;
    }
}
