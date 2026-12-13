//! Automatic geometry cues: walls, buildings and heights from what the cameras saw (ADR-0073).
//!
//! The input is evidence already placed in the site frame (metres, +x east, +y north, z up) by
//! the camera poses: where people were when part or all of their body was cut off, ground-mask
//! boundaries, wall corners (ADR-0071 mount cues or corners seen in a picture), the top edge of a
//! structure seen at an elevation angle, and PTZ panorama edges. [`estimate`] turns it into
//! structures with height ranges, each tagged with the cues that support it.
//!
//! Rules that keep false structures out:
//! - A cut-off only says "something is between the camera and the person": it gives a ray, not
//!   a place. A place needs a second, independent cue on that ray: a ground-mask boundary, a
//!   corner, or a ray from another camera whose position is known well enough.
//! - A wall needs repeated support (two or more tracks) or two independent kinds of cue. One
//!   track, a track that leaves the frame, or a lone ground-mask boundary is never a wall.
//! - A building needs two walls meeting at a corner; clutter that gives no straight edge never
//!   becomes one.
//! - Height is a range from measurements; with none it stays unknown. When measurements
//!   disagree, the range widens to cover them all.
//! - A panorama edge has no baseline, so it adds angular coverage and never depth.

mod anchor;
mod cameras;
mod fit;
mod height;
mod structures;
mod vec2;

#[cfg(all(test, feature = "synth"))]
mod synth_eval;
#[cfg(test)]
mod tests;

use crate::estimate::Estimate;

pub use cameras::person_height;

/// Everything the estimator reads, in the site frame.
#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct CueSet {
    /// The cameras the cues were seen from.
    #[cfg_attr(feature = "serde", serde(default))]
    pub cameras: Vec<CameraCue>,
    /// Places where a person's body was cut off.
    #[cfg_attr(feature = "serde", serde(default))]
    pub cutoffs: Vec<Cutoff>,
    /// Ground-mask boundaries: where the ground a camera sees stops.
    #[cfg_attr(feature = "serde", serde(default))]
    pub ground_edges: Vec<GroundEdge>,
    /// Wall corners: ADR-0071 mount cues or corners seen in a picture.
    #[cfg_attr(feature = "serde", serde(default))]
    pub corners: Vec<CornerCue>,
    /// Top edges of structures seen at an elevation angle.
    #[cfg_attr(feature = "serde", serde(default))]
    pub top_edges: Vec<TopEdgeCue>,
    /// Structural edges seen in a PTZ panorama.
    #[cfg_attr(feature = "serde", serde(default))]
    pub panorama: Vec<PanoramaCue>,
}

/// One camera's place and height.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct CameraCue {
    /// Camera id, unique in the set.
    pub id: u32,
    /// Position on the ground plane.
    pub xy: [f32; 2],
    /// Standard deviation of `xy`, metres. Rays from cameras placed worse than
    /// [`MAX_MATCH_SIGMA_M`] are not matched with other cameras.
    pub xy_sigma_m: f32,
    /// Lens height above the ground, when the pose already knows it.
    #[cfg_attr(feature = "serde", serde(default))]
    pub height: Option<Estimate<f32>>,
    /// The picture geometry, needed to read `people`.
    #[cfg_attr(feature = "serde", serde(default))]
    pub view: Option<ViewCue>,
    /// Foot and head pixels of standing people, for the person-box height calibration.
    #[cfg_attr(feature = "serde", serde(default))]
    pub people: Vec<[[f32; 2]; 2]>,
}

/// Picture geometry of a camera: what [`crate::PinholeCamera`] needs besides the height.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ViewCue {
    /// Focal length, pixels.
    pub f_px: f32,
    /// Principal point, pixels.
    pub cx: f32,
    /// Principal point, pixels.
    pub cy: f32,
    /// Downward tilt from the horizon, radians.
    pub tilt_rad: f32,
    /// Roll, radians.
    pub roll_rad: f32,
}

/// A person whose body was cut off, seen by one camera.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Cutoff {
    /// The camera that saw it.
    pub camera: u32,
    /// The track it belongs to; cut-offs of one track count as one piece of support.
    pub track: u32,
    /// The person's ground position at the cut-off.
    pub person: [f32; 2],
    /// What was cut off.
    pub kind: CutoffKind,
}

/// How a person's body was cut off.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum CutoffKind {
    /// The body below `hidden_below_m` (metres above the person's feet) was hidden: the
    /// occluder's top lies on the line from the camera to that point.
    Partial {
        /// Height on the body where the visible part starts.
        hidden_below_m: f32,
    },
    /// The whole person vanished in the middle of the picture: something taller than the line
    /// of sight to the head stands in front.
    Vanished,
    /// The person left the picture. Never evidence of a structure.
    FrameEdge,
}

/// A ground-mask boundary seen by one camera.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct GroundEdge {
    /// The camera that saw it.
    pub camera: u32,
    /// The boundary's two ends.
    pub ends: [[f32; 2]; 2],
    /// Standard deviation of the boundary across its length, metres.
    pub sigma_m: f32,
}

/// A wall corner: an ADR-0071 mount cue (the camera sits on a wall or in a corner) or a corner
/// seen in a picture.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct CornerCue {
    /// The camera it came from.
    pub camera: u32,
    /// Where the corner is.
    pub at: [f32; 2],
    /// Standard deviation of `at`, metres.
    pub sigma_m: f32,
}

/// The top edge of a structure seen from one camera.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct TopEdgeCue {
    /// The camera that saw it.
    pub camera: u32,
    /// Site bearing of the line of sight, radians clockwise from +y.
    pub bearing_rad: f32,
    /// Angle of the top edge above the horizon, radians.
    pub elevation_rad: f32,
    /// Standard deviation of `elevation_rad`, radians.
    pub sigma_rad: f32,
}

/// A structural edge seen in a PTZ panorama: a bearing with no depth.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PanoramaCue {
    /// The camera that swept.
    pub camera: u32,
    /// Site bearing of the edge, radians clockwise from +y.
    pub bearing_rad: f32,
    /// Edge strength in `[0, 1]`.
    pub strength: f32,
}

/// Rays from cameras with a position standard deviation above this are not matched across
/// cameras: their crossing would place a wall wherever the pose error puts it.
pub const MAX_MATCH_SIGMA_M: f32 = 0.5;

/// What the estimator found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Findings {
    /// Walls and buildings.
    pub structures: Vec<FoundStructure>,
    /// Camera heights, with the passive height of the people each camera saw.
    pub cameras: Vec<CameraFinding>,
    /// Bearings a panorama saw an edge at, with no depth.
    pub coverage: Vec<PanoramaCue>,
}

/// A wall or a building.
#[derive(Clone, Debug, PartialEq)]
pub struct FoundStructure {
    /// Wall or building.
    pub kind: FoundKind,
    /// Ground outline: two or more points for a wall, a closed ring (first point not repeated)
    /// for a building.
    pub points: Vec<[f32; 2]>,
    /// Height range; both ends `None` when nothing measured it.
    pub height: HeightBound,
    /// How far the outline may be off, metres (one standard deviation).
    pub uncertainty_m: f32,
    /// How sure the estimator is that the structure exists, in `[0, 1]`.
    pub confidence: f32,
    /// The cameras whose cues support it, ascending.
    pub cameras: Vec<u32>,
    /// The kinds of cue that support it.
    pub support: Support,
}

/// Wall or building.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FoundKind {
    /// An open line.
    Wall,
    /// A closed footprint.
    Building,
}

/// A height range in metres above the ground.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HeightBound {
    /// At least this tall, when bounded.
    pub min_m: Option<f32>,
    /// At most this tall, when bounded.
    pub max_m: Option<f32>,
    /// The fused measurement behind the range, when there was one.
    pub estimate: Option<Estimate<f32>>,
}

impl HeightBound {
    /// True when nothing bounds the height.
    pub fn is_unknown(&self) -> bool {
        self.min_m.is_none() && self.max_m.is_none()
    }
}

/// The cues behind a structure.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Support {
    /// Distinct tracks whose cut-offs fall on it.
    pub tracks: u32,
    /// Ground-mask boundaries along it.
    pub ground_edges: u32,
    /// Corners on it.
    pub corners: u32,
    /// Cut-off rays from two cameras that cross on it.
    pub crossings: u32,
    /// Top-edge sightings that measured its height.
    pub top_edges: u32,
    /// Panorama edges at its ends (coverage only).
    pub panorama: u32,
}

impl Support {
    /// The number of independent kinds of placement cue: cut-offs, ground mask, corners and
    /// cross-camera crossings.
    pub fn kinds(&self) -> u32 {
        [self.tracks, self.ground_edges, self.corners, self.crossings]
            .iter()
            .filter(|&&n| n > 0)
            .count() as u32
    }
}

/// A camera's height and the people it saw.
#[derive(Clone, Debug, PartialEq)]
pub struct CameraFinding {
    /// Camera id.
    pub id: u32,
    /// Lens height: the pose's, fused with the person-box calibration when both exist.
    pub height: Option<Estimate<f32>>,
    /// Height of each person the camera saw, from its boxes and `height`.
    pub person_heights: Vec<Estimate<f32>>,
}

/// Finds walls, buildings and heights in `cues` (see the module docs).
///
/// A cue with a non-finite coordinate, angle or sigma, or one from a camera whose position is not
/// finite, is skipped: it cannot place anything, and a NaN sigma must not read as a precise one.
pub fn estimate(cues: &CueSet) -> Findings {
    let cues = &finite_cues(cues);
    let cameras = cameras::resolve(&cues.cameras);
    let anchors = anchor::anchors(cues, &cameras);
    let walls = fit::walls(cues, &anchors);
    let structures = structures::assemble(cues, &cameras, walls);
    Findings {
        structures,
        cameras,
        coverage: cues.panorama.clone(),
    }
}

/// `cues` without the cues that carry a non-finite number. The cameras stay, so every camera
/// still gets a finding.
fn finite_cues(cues: &CueSet) -> CueSet {
    let placed = |id: u32| {
        !cues.cameras.iter().any(|c| {
            c.id == id && !(c.xy.iter().all(|v| v.is_finite()) && c.xy_sigma_m.is_finite())
        })
    };
    let ok = |values: &[f32]| values.iter().all(|v| v.is_finite());
    CueSet {
        cameras: cues.cameras.clone(),
        cutoffs: cues
            .cutoffs
            .iter()
            .filter(|c| {
                placed(c.camera)
                    && ok(&c.person)
                    && match c.kind {
                        CutoffKind::Partial { hidden_below_m } => hidden_below_m.is_finite(),
                        CutoffKind::Vanished | CutoffKind::FrameEdge => true,
                    }
            })
            .copied()
            .collect(),
        ground_edges: cues
            .ground_edges
            .iter()
            .filter(|e| placed(e.camera) && ok(&e.ends[0]) && ok(&e.ends[1]) && ok(&[e.sigma_m]))
            .copied()
            .collect(),
        corners: cues
            .corners
            .iter()
            .filter(|c| placed(c.camera) && ok(&c.at) && ok(&[c.sigma_m]))
            .copied()
            .collect(),
        top_edges: cues
            .top_edges
            .iter()
            .filter(|t| placed(t.camera) && ok(&[t.bearing_rad, t.elevation_rad, t.sigma_rad]))
            .copied()
            .collect(),
        panorama: cues
            .panorama
            .iter()
            .filter(|p| placed(p.camera) && ok(&[p.bearing_rad, p.strength]))
            .copied()
            .collect(),
    }
}
