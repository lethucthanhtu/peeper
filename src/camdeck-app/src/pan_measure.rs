//! Measure how far one PTZ camera can turn, by turning it to both ends (ADR-0074).
//!
//! Only the owner starts this, for one camera at a time, after a confirm dialog. Peeper pans the
//! camera left until it stops, then right until it stops, then stops it and brings it back:
//! - **Closed loop** (the camera reports its position): an end is reached when the reported pan
//!   stops changing for a few reads in a row; a pan that jumps across the ±1 seam means the
//!   camera turns all the way round.
//! - **Open loop** (no position, e.g. cloud cameras): an end is reached when the picture stops
//!   moving for a few frames while the move command still runs.
//!
//! Degrees come from the pictures of the sweep when frames are available: the frame-to-frame
//! shift (the same estimator as the panorama sweep, ADR-0046) times the field of view. Without
//! frames, or when a pair of frames cannot be matched, the degrees stay unknown.
//!
//! Every way out (an end found, a failure, a timeout, a cancel) sends a stop and brings the
//! camera back home: to the home preset when there is one, else back to the pan it started at
//! (closed loop) or for the time it took to get there (open loop, best effort).

mod frames;
mod home;
mod run;
mod stall;
#[cfg(test)]
mod tests;

pub use frames::{Frames, Pictures};
pub use run::measure;
pub use stall::{Stall, wrapped};

use std::time::Duration;

use camdeck_core::ids::PresetId;

/// How fast the camera turns while measuring, generic velocity (a moderate speed).
pub const SPEED: f32 = 0.3;
/// Time between two reads of the position or the picture.
pub const TICK: Duration = Duration::from_millis(500);
/// Each move command ends by itself after this long, so a lost app cannot leave it turning.
pub const KEEP_ALIVE: Duration = Duration::from_secs(2);
/// Longest one direction may take before the measurement gives up.
pub const DIRECTION_TIMEOUT: Duration = Duration::from_secs(60);
/// Longest the way back may take when there is no home preset.
pub const RETURN_TIMEOUT: Duration = Duration::from_secs(60);
/// How long a camera without a position waits for its first picture before it is called blind: a
/// tile that was asleep needs time to open its stream again.
pub const PICTURE_WAIT: Duration = Duration::from_secs(20);
/// Reads in a row without change that make an end.
pub const STALL_READS: u32 = 3;
/// A pan change below this many generic units is no movement.
pub const PAN_EPS: f32 = 0.002;
/// A picture shift of at most this many thumbnail pixels is no movement.
pub const STILL_PX: f32 = 1.0;
/// Close enough to the starting pan on the way back, generic units.
pub const HOME_EPS: f32 = 0.01;

/// What the owner asked for.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Request {
    /// The preset to recall at the end, when the camera has a home preset.
    pub home: Option<PresetId>,
    /// The camera's horizontal field of view, degrees, when known (for degrees from pictures).
    pub hfov_deg: Option<f32>,
}

/// Where a measurement is, for the progress line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Turning left to the first end.
    Left,
    /// Turning right to the other end.
    Right,
    /// Coming back to where it started.
    Returning,
}

/// Why a measurement gave no range. The camera was stopped and sent home, except after
/// [`Failure::TakenOver`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// One direction took longer than [`DIRECTION_TIMEOUT`].
    Timeout,
    /// The owner cancelled, the camera was removed, or the app is closing.
    Cancelled,
    /// Someone moved the camera themselves: it was only stopped, and not sent back.
    TakenOver,
    /// The camera refused a move or a read.
    Camera(String),
    /// No position and no picture to tell where the camera is.
    Blind,
    /// Neither the position nor the picture ever changed: the camera did not seem to turn.
    NoMovement,
    /// The camera turned to both ends, but neither its position nor its pictures tell how far.
    NoDegrees,
}
