//! PTZ panorama scan support (ADR-0046): the scan manifest, panorama geometry, the helper
//! protocol, and (behind features) the stitcher and synthetic test data.
//!
//! The default build is light on purpose: [`manifest`], [`geom`] and [`protocol`] depend only on
//! `serde`, so the app can read a scan and map clicks on a panorama to camera angles without
//! linking any image code. The heavy parts live behind features:
//!
//! - `stitch`: the stitcher and the `peeper-stitch` helper that runs it out of process;
//! - `synth`: a synthetic panorama, a view renderer and a fake open-loop PTZ camera for tests.
//!
//! Nothing here opens a camera or a network connection. The stitcher reads frames only from the
//! scan folder it is given.

pub mod geom;
#[cfg(any(feature = "stitch", feature = "synth"))]
mod jpeg;
pub mod manifest;
pub mod protocol;
#[cfg(feature = "stitch")]
pub mod stitch;
#[cfg(feature = "synth")]
pub mod synth;
