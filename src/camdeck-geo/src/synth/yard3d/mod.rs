//! Seeded synthetic 2.5D yard fixtures, including geometry and observation truth.

#[cfg(test)]
mod tests;
mod types;

pub use types::{
    CameraMountTruth, CameraTruth, GroundMaskEdge, HardCase, OccluderKind, OccluderTruth,
    PanoramaEdge, PersonPointTruth, PersonTrackTruth, StructureTruth, TruthSide, Yard3d, yard3d,
};
