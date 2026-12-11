//! The pictures of a sweep: where frames come from, and the degrees they add up to.

use std::time::Duration;

use camdeck_core::traits::BoxFuture;
use camdeck_pano::geom::{Thumb, thumb_shift};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::{Failure, PICTURE_WAIT, TICK};

/// Largest shift between two frames the matcher looks for, share of the frame width.
const MAX_DX: f64 = 0.6;
/// Largest vertical shift the matcher looks for, share of the frame height.
const MAX_DY: f64 = 0.15;
/// A match below this correlation does not count: the degrees become unknown.
const MIN_NCC: f64 = 0.5;

/// Where the low-resolution frames of the camera being measured come from: the decoded live
/// picture, never a device snapshot.
pub trait Frames: Send + Sync {
    /// The current frame as a greyscale thumbnail, or `None` when there is no picture.
    fn grab(&self) -> BoxFuture<'_, Option<Thumb>>;
}

/// No pictures: positions alone.
impl Frames for () {
    fn grab(&self) -> BoxFuture<'_, Option<Thumb>> {
        Box::pin(async { None })
    }
}

/// Longest one grab of a sweep may take. A tile that just restarted can keep a grab waiting for
/// seconds; the sweep reads the position every [`TICK`], so a late picture counts as a missing one.
pub(super) const GRAB_WAIT: Duration = Duration::from_millis(1000);

/// One grab of a sweep: the picture, or `None` when there is none within [`GRAB_WAIT`]. A cancel
/// ends it at once, so the camera is not left turning while a picture is awaited.
pub(super) async fn grab_within(
    frames: &dyn Frames,
    cancel: &CancellationToken,
) -> Result<Option<Thumb>, Failure> {
    tokio::select! {
        () = cancel.cancelled() => Err(Failure::Cancelled),
        frame = tokio::time::timeout(GRAB_WAIT, frames.grab()) => Ok(frame.ok().flatten()),
    }
}

/// Waits for the first picture, for at most [`PICTURE_WAIT`]: a tile that was asleep needs a
/// moment to open its stream again. `Ok(false)` means no picture came in time; a cancel ends the
/// wait at once.
pub async fn wait_for_picture(
    frames: &dyn Frames,
    cancel: &CancellationToken,
) -> Result<bool, Failure> {
    let began = Instant::now();
    let deadline = began + PICTURE_WAIT;
    loop {
        let grabbed = tokio::select! {
            () = cancel.cancelled() => return Err(Failure::Cancelled),
            frame = tokio::time::timeout_at(deadline, frames.grab()) => frame.ok().flatten(),
        };
        if grabbed.is_some() {
            tracing::info!(
                target: "pan-measure",
                waited_ms = began.elapsed().as_millis() as u64,
                "pan-measure: live picture ready"
            );
            return Ok(true);
        }
        if began.elapsed() >= PICTURE_WAIT {
            return Ok(false);
        }
        tokio::select! {
            () = cancel.cancelled() => return Err(Failure::Cancelled),
            () = tokio::time::sleep(TICK) => {}
        }
    }
}

/// Adds up the horizontal shift of the frames of one sweep.
#[derive(Clone, Debug, Default)]
pub struct Pictures {
    last: Option<Thumb>,
    /// Sum of the shifts, share of the frame width.
    widths: f64,
    /// A pair of frames could not be matched: the sum is not to be trusted.
    lost: bool,
    /// Some pair of frames showed movement.
    moved: bool,
}

impl Pictures {
    /// Feeds the next frame; returns how far the picture moved since the last one, thumbnail
    /// pixels (`None` for the first frame, or when the two could not be matched).
    pub fn feed(&mut self, frame: Thumb) -> Option<f32> {
        let last = self.last.replace(frame)?;
        let current = self.last.as_ref()?;
        match thumb_shift(&last, current, MAX_DX, MAX_DY) {
            Some(s) if s.ncc >= MIN_NCC => {
                let px = s.dx.unsigned_abs() as f32;
                if px > super::STILL_PX {
                    self.moved = true;
                }
                self.widths += f64::from(s.dx.unsigned_abs()) / current.width.max(1) as f64;
                Some(px)
            }
            _ => {
                self.lost = true;
                self.moved = true;
                None
            }
        }
    }

    /// Degrees the picture turned over the sweep for a field of view of `hfov_deg`, when every
    /// pair of frames matched.
    pub fn degrees(&self, hfov_deg: Option<f32>) -> Option<f32> {
        let hfov = hfov_deg.filter(|h| h.is_finite() && *h > 0.0)?;
        (!self.lost && self.last.is_some()).then(|| (self.widths * f64::from(hfov)) as f32)
    }

    /// Whether the picture showed any movement.
    pub fn moved(&self) -> bool {
        self.moved
    }
}
