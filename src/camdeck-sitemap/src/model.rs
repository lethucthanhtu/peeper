//! Site and learned file formats: versioned, unknown-field tolerant (task M1).
//!
//! Two JSON files describe what the map knows; this module only turns them into bytes and back
//! (the atomic write and the folder are the app's job):
//! - [`SiteFile`] is derived by Build map: camera poses, the occupancy grid and the blind spots.
//!   The owner's edits and the names of blind spots live in it too and are carried over by
//!   [`SiteFile::rebuilt`], anchored to a [`ViewKey`] or a stable blind-spot key.
//! - [`Spatial`] is the optional 2.5D part of the site file: buildings, walls, ground heights
//!   and camera mounts, each marked detected or owner-entered (ADR-0073).
//! - [`LearnedFile`] keeps aggregates across rebuilds: entry/exit zones, transit-time histograms
//!   and running height sums. It holds no tracks, no appearance data and no per-crossing
//!   timestamps.
//!
//! A file with a newer `version` than this build knows opens read-only and keeps every field it
//! does not understand; the same goes for unknown fields at the top level of a file of the
//! current version.

mod file;
mod heading;
mod learned;
#[cfg(test)]
mod learned_tests;
mod range;
mod reach;
#[cfg(test)]
mod reach_tests;
mod rebuild;
mod site;
mod spatial;
#[cfg(test)]
mod tests;

pub use file::{FileError, Opened};
pub use learned::{HeightAgg, LEARNED_VERSION, LearnedFile, SinkCounts};
pub use range::{DEFAULT_DEG_PER_UNIT, MIN_UNITS, PanRange, RangeSource, deg_per_unit};
pub use reach::{FRAME_HFOV_DEG, PanReach};
pub use site::{BlindSpotEntry, Origin, OwnerEdit, SITE_VERSION, SiteFile};
pub use spatial::{
    GroundSample, HeightRange, Mount, MountEstimate, NearestWall, Placement, PoseBasis, Provenance,
    Side, Spatial, Structure, StructureKind, geometry,
};
