//! Public truth schema for generated 2.5D yards.

use super::super::yard::{Yard, YardCamera};

/// A known extruded structure footprint in site metres.
#[derive(Clone, Debug, PartialEq)]
pub struct StructureTruth {
    /// Stable structure key.
    pub id: u32,
    /// `true` for a closed building footprint, false for an open wall.
    pub building: bool,
    /// Ground-plane outline in site metres.
    pub points: Vec<[f32; 2]>,
    /// Minimum and maximum supported height in metres.
    pub height_m: [f32; 2],
}

/// Kind of a known opaque object.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OccluderKind {
    /// A fixed, solid object.
    Solid,
    /// Foliage-like clutter that must not be treated as a building.
    FoliageLike,
    /// A moving object that can create a false track cutoff.
    MovingObject,
}

/// An opaque object with a stable identity and geometry.
#[derive(Clone, Debug, PartialEq)]
pub struct OccluderTruth {
    /// Stable object key.
    pub id: u32,
    /// Classification that distinguishes clutter from structures.
    pub kind: OccluderKind,
    /// Ground footprint in site metres.
    pub footprint: super::super::geom::Polygon,
    /// Height range in metres.
    pub height_m: [f32; 2],
}

/// Mount class expressed independently of the sitemap crate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CameraMountTruth {
    /// Indoors within a building.
    Indoor,
    /// Outdoors and not attached to a known structure.
    Outdoor,
    /// Attached to a wall on a given side.
    OnWall { structure: u32, side: TruthSide },
    /// Evidence does not identify a mount.
    Unknown,
}

/// Side of an outline when traversed in point order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TruthSide {
    /// To the left of the outline direction.
    Left,
    /// To the right of the outline direction.
    Right,
}

/// A camera pose and mounting truth.
#[derive(Clone, Debug, PartialEq)]
pub struct CameraTruth {
    /// Lens, world position and heading, in the same convention as [`YardCamera`].
    pub camera: YardCamera,
    /// Index in `Yard::cameras`; `None` for a supplemental camera absent from the base yard.
    pub yard_camera_index: Option<usize>,
    /// Lens height above local ground, metres.
    pub height_m: f32,
    /// Downward home-view tilt from horizontal, degrees.
    pub tilt_deg: f32,
    /// Ground-relative mounting truth.
    pub mount: CameraMountTruth,
    /// Whether a wall corner is visibly projected in this camera's image.
    pub wall_cue_visible: bool,
    /// True when an indoor camera's home heading points toward the building boundary.
    pub looks_outward: bool,
}

/// One known foot/head sample on a track.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PersonPointTruth {
    /// Time since scene start, seconds.
    pub time_s: f32,
    /// Ground point at the feet, site metres.
    pub foot: [f32; 3],
    /// Head position in site metres and height.
    pub head: [f32; 3],
}

/// A known track with an endpoint occluder or an explicit frame/motion exit.
#[derive(Clone, Debug, PartialEq)]
pub struct PersonTrackTruth {
    /// Stable track id.
    pub id: u32,
    /// Camera that observed the track.
    pub camera: usize,
    /// Ordered foot/head samples.
    pub points: Vec<PersonPointTruth>,
    /// Static or moving object responsible for the observed cutoff, if any.
    pub occluder_id: Option<u32>,
    /// Detector dropouts aligned with `points`.
    pub missed_detection: Vec<bool>,
    /// True for an independently moving object rather than a person.
    pub moving_object: bool,
}

/// Ground-mask observation of a shared or camera-local world boundary.
#[derive(Clone, Debug, PartialEq)]
pub struct GroundMaskEdge {
    /// Camera index.
    pub camera: usize,
    /// Identity of the surveyed boundary observed across views.
    pub boundary_id: u32,
    /// Projected pixel endpoints.
    pub pixels: [[f32; 2]; 2],
    /// Site-coordinate ground endpoints as observed by this camera.
    pub world: [[f32; 2]; 2],
    /// Shared, unperturbed site-coordinate boundary endpoints.
    pub reference_world: [[f32; 2]; 2],
}

/// A panorama structural corner observation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PanoramaEdge {
    /// Camera index.
    pub camera: usize,
    /// Structure whose corner is observed.
    pub structure_id: u32,
    /// Relative PTZ yaw from the camera's home heading, degrees in `[0, 360)`.
    pub relative_yaw_deg: f32,
    /// Absolute site bearing to the observed structure corner, degrees in `[0, 360)`.
    pub site_yaw_deg: f32,
    /// Corner position that generated the observation.
    pub corner: [f32; 2],
    /// Edge strength in `[0, 1]`.
    pub strength: f32,
}

/// A deliberate ambiguity or failure mode derived from generated evidence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HardCase {
    /// At least one camera has no wall cue in its projected image.
    NoWall,
    /// Foliage-like clutter is present as an opaque non-structure.
    FoliageClutter,
    /// A person detection is intentionally missed.
    MissedDetection,
    /// A track ends at the moving-object occluder, not a static structure.
    MovingObjectFalseOccluder,
    /// Camera observations of one ground boundary disagree.
    ViewDisagreement,
}

/// Deterministic 2.5D site fixture with geometry and deliberately imperfect observations.
#[derive(Clone, Debug, PartialEq)]
pub struct Yard3d {
    /// Existing synthetic yard and its unchanged 2D truth.
    pub yard: Yard,
    /// Ground samples `(x, y, z)` in site metres.
    pub ground: Vec<[f32; 3]>,
    /// Known walls and buildings with height bounds.
    pub structures: Vec<StructureTruth>,
    /// Cameras with pose and mount truth.
    pub cameras: Vec<CameraTruth>,
    /// Opaque objects, including foliage and a moving false occluder.
    pub occluders: Vec<OccluderTruth>,
    /// Known person and moving-object tracks.
    pub tracks: Vec<PersonTrackTruth>,
    /// Ground-mask edges with image/world correspondences.
    pub ground_mask_edges: Vec<GroundMaskEdge>,
    /// PTZ panorama observations tied to actual structure corners.
    pub panorama_edges: Vec<PanoramaEdge>,
    /// Hard cases encoded in the data.
    pub hard_cases: Vec<HardCase>,
}
