//! Self-calibration: tilt and roll from vanishing lines, camera height from people (task A3).
//!
//! Everything here is pure maths on pixel coordinates; the camera's own `tilt_rad`, `roll_rad`
//! and `height_m` are never read as measurements (only its focal length, principal point and
//! lens distortion are). Nothing in this module can move a camera.

mod height;
mod vp;

use crate::camera::PinholeCamera;
use crate::estimate::Estimate;

/// A straight image segment between two pixels, e.g. a detected pole or wall edge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Segment {
    /// First end in pixels.
    pub a: [f32; 2],
    /// Second end in pixels.
    pub b: [f32; 2],
}

/// Tilt and roll of `cam` in radians (as `(tilt, roll)` estimates) from segments of vertical
/// structures such as poles, door frames and wall corners.
///
/// The segments converge on the vertical vanishing point; outliers are removed with seeded RANSAC
/// and the rest are fitted by length-weighted least squares. The variances come from a
/// leave-one-out jackknife, so a poor spread of lines gives a wide estimate. The camera is
/// assumed to look down (`tilt >= 0`). `None` when fewer than three usable segments agree.
pub fn tilt_roll_from_lines(
    lines: &[Segment],
    cam: &PinholeCamera,
) -> Option<(Estimate<f32>, Estimate<f32>)> {
    vp::tilt_roll(lines, cam)
}

/// Camera height in metres from `(foot, head)` pixel pairs of standing people, given the camera's
/// tilt, roll, focal length and distortion (its `height_m` is ignored).
///
/// Each person is assumed 1.7 m tall with a standard deviation of 0.1 m; a single person gives a
/// wide covariance (a `Rough` label) that shrinks as more people agree. `None` when no pair is
/// usable.
pub fn height_from_people(
    cam: &PinholeCamera,
    people: &[([f32; 2], [f32; 2])],
) -> Option<Estimate<f32>> {
    height::height_from_people(cam, people)
}

/// Distance in metres between a ground point at `range_m` straight ahead of `cam` and where it
/// lands when the pixel showing it is projected with a tilt off by `tilt_error_rad`.
///
/// Spec 9.1: the error is about `R^2 / h` per radian. `None` when the camera or a projection is
/// invalid.
pub fn ground_error_from_tilt_error_m(
    cam: &PinholeCamera,
    range_m: f32,
    tilt_error_rad: f32,
) -> Option<f32> {
    let truth = [0.0, range_m];
    let px = cam.ground_to_image(truth)?;
    let wrong = PinholeCamera {
        tilt_rad: cam.tilt_rad + tilt_error_rad,
        ..*cam
    };
    let g = wrong.image_to_ground(px)?;
    let err = (g[0] - truth[0]).hypot(g[1] - truth[1]);
    err.is_finite().then_some(err)
}

#[cfg(test)]
mod tests;
