//! Pure geometry for the spatial map (ADR-0064): estimates with uncertainty, the pinhole camera
//! model with lens distortion, and the ground-plane maths built on them.
//!
//! This crate has no I/O, no clock and no dependencies, so every result is deterministic and
//! testable with plain numbers.

pub mod camera;
pub mod estimate;

pub use camera::{CalibError, PinholeCamera};
pub use estimate::{ConfidenceLabel, CovOf, Estimate, Method, Source};
