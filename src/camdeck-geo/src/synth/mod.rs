//! Synthetic yard for tests and evaluation (task F1).
//!
//! Everything here is invented: a deterministic yard of three to five cameras along a bending
//! route, with one parked obstacle, an overlap between the first two cones and blind gaps between
//! the others. [`walk`] projects walkers through every camera with
//! [`crate::camera::PinholeCamera`] and emits image-space detections; [`ground_frame`] emits
//! poles and standing people for calibration tests. No pixels, no real-site data, no clock: the
//! same seed always gives the same output.
//! [`yard3d`] adds seeded 2.5D site geometry, per-camera mount truth and geometric observation
//! cues for evaluator lanes; it does not alter [`yard`].
//!
//! World frame: metres, +x east, +y north, camera 0 at the origin looking along +y. A camera's
//! yaw is its heading in radians, 0 along +y and clockwise positive, which is the convention of
//! [`crate::solve`]: a camera-frame point `p` is `R(yaw) p + position` in the world.

mod containment;
mod frame;
mod geom;
mod mount;
mod rng;
mod truth;
mod view;
mod walkers;
mod yard;
mod yard3d;

pub use containment::{
    CaseKind, CaseLabel, ContainmentCase, Decision, P_IN_DRAWS, T2, containment_cases, decide, p_in,
};
pub use frame::{SynthFrame, ground_frame};
pub use geom::Polygon;
pub use mount::{Mounting, mounted_yard};
pub use truth::{BlindSpot, TransitTruth, Truth};
pub use view::SEE_RANGE_M;
pub use walkers::{SynthClass, SynthDetection, walk};
pub use yard::{Yard, YardCamera, yard};
pub use yard3d::{
    CameraMountTruth, CameraTruth, GroundMaskEdge, HardCase, OccluderKind, OccluderTruth,
    PanoramaEdge, PersonPointTruth, PersonTrackTruth, StructureTruth, TruthSide, Yard3d, yard3d,
};

/// Nominal walking speed in metres per second used for truth transit times.
pub const WALK_SPEED_MPS: f32 = 1.3;
/// Height of a standing person in metres.
pub const PERSON_HEIGHT_M: f32 = 1.7;
/// Height of a calibration pole in metres.
pub const POLE_HEIGHT_M: f32 = 1.5;

#[cfg(test)]
mod tests;
