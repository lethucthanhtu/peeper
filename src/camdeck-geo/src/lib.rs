//! Pure geometry for the spatial map (ADR-0064): estimates with uncertainty, the pinhole camera
//! model with lens distortion, and the ground-plane maths built on them.
//!
//! This crate has no I/O, no clock and no dependencies, so every result is deterministic and
//! testable with plain numbers.

pub mod calib;
pub mod camera;
pub mod cues;
pub mod estimate;
pub mod grid;
pub mod homography;
pub mod ransac;
pub mod solve;
#[cfg(feature = "synth")]
pub mod synth;

pub use camera::{CalibError, PinholeCamera};
pub use estimate::{ConfidenceLabel, CovOf, Estimate, Method, Source};
