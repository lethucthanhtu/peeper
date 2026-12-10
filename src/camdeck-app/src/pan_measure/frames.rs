//! The pictures of a sweep: where frames come from, and the degrees they add up to.

use camdeck_core::traits::BoxFuture;
use camdeck_pano::geom::{Thumb, thumb_shift};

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
        let Some(last) = self.last.replace(frame) else {
            return None;
        };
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
