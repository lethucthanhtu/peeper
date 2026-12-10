//! The pinhole model of one frame and its pose on the viewing sphere.

use super::mat3::{self, Mat3, Vec3};

/// Pixel size and focal length of a frame. Pixels are square and the principal point is the
/// frame centre.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameGeometry {
    pub width: u32,
    pub height: u32,
    /// Focal length in pixels of this frame's width and height.
    pub focal_px: f64,
}

impl FrameGeometry {
    /// The geometry of a `width` x `height` frame with the given horizontal field of view.
    pub fn from_hfov(width: u32, height: u32, hfov_deg: f64) -> Self {
        let focal_px = f64::from(width) / 2.0 / (hfov_deg.to_radians() / 2.0).tan();
        Self {
            width,
            height,
            focal_px,
        }
    }

    /// Horizontal field of view in degrees.
    pub fn hfov_deg(&self) -> f64 {
        2.0 * (f64::from(self.width) / 2.0 / self.focal_px)
            .atan()
            .to_degrees()
    }

    /// Vertical field of view in degrees.
    pub fn vfov_deg(&self) -> f64 {
        2.0 * (f64::from(self.height) / 2.0 / self.focal_px)
            .atan()
            .to_degrees()
    }
}

/// Where a frame points: yaw (right is positive), pitch (up is positive) and roll about the
/// optical axis, all in degrees. Roll is positive clockwise as seen in the picture.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pose {
    pub yaw: f64,
    pub pitch: f64,
    pub roll: f64,
}

impl Pose {
    /// A pose without roll.
    pub fn new(yaw: f64, pitch: f64) -> Self {
        Self {
            yaw,
            pitch,
            roll: 0.0,
        }
    }

    /// The rotation taking camera coordinates to world coordinates.
    pub fn rotation(&self) -> Mat3 {
        let (sy, cy) = self.yaw.to_radians().sin_cos();
        let (sp, cp) = self.pitch.to_radians().sin_cos();
        let (sr, cr) = self.roll.to_radians().sin_cos();
        let ry = [[cy, 0.0, sy], [0.0, 1.0, 0.0], [-sy, 0.0, cy]];
        let rx = [[1.0, 0.0, 0.0], [0.0, cp, -sp], [0.0, sp, cp]];
        let rz = [[cr, -sr, 0.0], [sr, cr, 0.0], [0.0, 0.0, 1.0]];
        mat3::mul(&mat3::mul(&ry, &rx), &rz)
    }

    /// The pose of a camera-to-world rotation.
    pub fn from_rotation(r: &Mat3) -> Self {
        let yaw = r[0][2].atan2(r[2][2]);
        let pitch = (-r[1][2]).clamp(-1.0, 1.0).asin();
        // Undo yaw and pitch; what is left is the roll about the optical axis.
        let (sy, cy) = yaw.sin_cos();
        let (sp, cp) = pitch.sin_cos();
        let ry_t = [[cy, 0.0, -sy], [0.0, 1.0, 0.0], [sy, 0.0, cy]];
        let rx_t = [[1.0, 0.0, 0.0], [0.0, cp, sp], [0.0, -sp, cp]];
        let rest = mat3::mul(&mat3::mul(&rx_t, &ry_t), r);
        let roll = rest[1][0].atan2(rest[0][0]);
        Self {
            yaw: yaw.to_degrees(),
            pitch: pitch.to_degrees(),
            roll: roll.to_degrees(),
        }
    }
}

/// Unit world direction for a yaw and pitch in degrees.
pub fn direction(yaw_deg: f64, pitch_deg: f64) -> Vec3 {
    let (sy, cy) = yaw_deg.to_radians().sin_cos();
    let (sp, cp) = pitch_deg.to_radians().sin_cos();
    [sy * cp, -sp, cy * cp]
}

/// Yaw and pitch in degrees of a world direction; yaw is in `-180..=180`.
pub fn angles_of(d: Vec3) -> (f64, f64) {
    let n = mat3::norm(d).max(1e-300);
    (
        d[0].atan2(d[2]).to_degrees(),
        (-d[1] / n).clamp(-1.0, 1.0).asin().to_degrees(),
    )
}

/// The yaw and pitch that the normalised frame position `(x, y)` looks at, with `(0, 0)` the top
/// left corner and `(1, 1)` the bottom right (the convention of `Ptz::point`).
pub fn frame_to_angles(geo: &FrameGeometry, pose: &Pose, x: f64, y: f64) -> (f64, f64) {
    let ray = [
        (x - 0.5) * f64::from(geo.width),
        (y - 0.5) * f64::from(geo.height),
        geo.focal_px,
    ];
    angles_of(mat3::mul_vec(&pose.rotation(), ray))
}

/// The normalised frame position at which `(yaw, pitch)` appears, which may lie outside
/// `0..=1` when the direction is outside the picture. `None` when it is behind the camera.
pub fn angles_to_frame(
    geo: &FrameGeometry,
    pose: &Pose,
    yaw: f64,
    pitch: f64,
) -> Option<(f64, f64)> {
    let local = mat3::mul_vec(&mat3::transpose(&pose.rotation()), direction(yaw, pitch));
    if local[2] <= 1e-9 {
        return None;
    }
    let x = local[0] / local[2] * geo.focal_px / f64::from(geo.width) + 0.5;
    let y = local[1] / local[2] * geo.focal_px / f64::from(geo.height) + 0.5;
    Some((x, y))
}

#[cfg(test)]
mod tests;
