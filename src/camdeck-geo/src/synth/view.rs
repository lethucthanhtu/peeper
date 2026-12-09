//! What a camera of the yard sees: image bounds, range and obstacle occlusion.

use super::geom::{Polygon, to_local};
use super::yard::YardCamera;
use crate::camera::PinholeCamera;

/// Farthest ground distance at which a person is still detected, in metres.
pub const SEE_RANGE_M: f32 = 24.0;

/// How a ground point relates to one camera.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Sight {
    /// Outside the image, out of range or behind the camera.
    Out,
    /// Inside the view cone but hidden behind an obstacle.
    Hidden,
    /// Visible.
    Seen,
}

/// Image size `(width, height)` of a camera, from its principal point.
pub(super) fn image_size(cam: &PinholeCamera) -> (f32, f32) {
    (2.0 * cam.cx, 2.0 * cam.cy)
}

/// Pixel of a point on the ground frame at `up_m` above it, or `None` behind the camera.
///
/// A raised point is a ground point seen from a camera that is `up_m` lower.
pub(super) fn raised_pixel(cam: &PinholeCamera, local: [f32; 2], up_m: f32) -> Option<[f32; 2]> {
    let lowered = PinholeCamera {
        height_m: cam.height_m - up_m,
        ..*cam
    };
    lowered.ground_to_image(local)
}

/// Whether camera `entry` sees the world point `p` on the ground.
pub(super) fn sight(entry: &YardCamera, p: [f32; 2], obstacles: &[Polygon]) -> Sight {
    let (cam, pos, yaw) = entry;
    let local = to_local(*pos, *yaw, p);
    if local[0].hypot(local[1]) > SEE_RANGE_M {
        return Sight::Out;
    }
    let (w, h) = image_size(cam);
    match cam.ground_to_image(local) {
        Some(px) if (0.0..w).contains(&px[0]) && (0.0..h).contains(&px[1]) => {
            if obstacles.iter().any(|o| o.blocks(*pos, p)) {
                Sight::Hidden
            } else {
                Sight::Seen
            }
        }
        _ => Sight::Out,
    }
}
