//! The panorama stitcher (ADR-0046 section 4). Pure Rust, no OpenCV.
//!
//! Open-loop cameras do not report where they point, so every frame's pan and tilt is recovered
//! from the pictures: FAST corners and BRIEF descriptors are matched between frames, a
//! `camdeck-geo` RANSAC homography is fitted per pair, and a bundle adjustment solves one
//! rotation per frame. The planned angles in the manifest are never used as input; only the
//! field of view prior is. The stitcher refuses to answer (typed [`StitchError`]) when the
//! frames do not chain, instead of placing them by guesswork.

mod budget;
mod error;
mod features;
mod gray;
mod job;
mod locate;
mod matching;
mod pairs;
pub(crate) mod parallel;
mod register;
mod render;
mod scan_io;
pub mod service;
mod solve;

pub use budget::{Budget, Progress};
pub use error::StitchError;
pub use job::{MAX_FRAMES, stitch_scan};
pub use locate::{Location, locate_frame};
