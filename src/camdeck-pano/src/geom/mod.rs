//! Panorama geometry (ADR-0046 sections 3 and 5): rotation maths, the pinhole frame model, the
//! equirectangular panorama grid used for click-to-point, and the thumbnail shift estimator the
//! relative sweep uses to size its pulses.
//!
//! Conventions, used everywhere in this crate: angles are degrees; yaw is positive to the right
//! (pan right) and pitch is positive upwards; the camera frame has x right, y down and z along
//! the optical axis; a pose rotates camera coordinates into the world frame, whose axes match the
//! camera frame of a view with yaw 0, pitch 0 and roll 0.

pub mod equirect;
pub mod frame;
pub mod mat3;
pub mod thumb;

pub use equirect::{Equirect, angles_to_equirect, equirect_to_angles};
pub use frame::{FrameGeometry, Pose, angles_to_frame, frame_to_angles};
pub use thumb::{Thumb, ThumbShift, thumb_shift};
