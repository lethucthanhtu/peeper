//! Pinhole camera with radial lens distortion, mounted at a height above flat ground.

use core::f32::consts::{FRAC_PI_2, PI};
use core::fmt;

/// Fixed-point steps used to invert the lens distortion.
const UNDISTORT_STEPS: usize = 10;
/// Smallest denominator or depth treated as "in front of the camera / below the horizon".
const MIN_DEPTH: f32 = 1e-6;
/// Largest accepted magnitude of the tilt in radians (straight up or straight down).
pub const MAX_TILT_RAD: f32 = FRAC_PI_2;
/// Largest accepted magnitude of the roll in radians (half a turn).
pub const MAX_ROLL_RAD: f32 = PI;
/// Largest accepted magnitude of a radial distortion coefficient; real lenses stay well below.
pub const MAX_DISTORTION: f32 = 10.0;

/// Why a camera calibration was rejected; `field` names the offending [`PinholeCamera`] field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalibError {
    /// The field is NaN or infinite.
    NonFinite {
        /// Name of the field.
        field: &'static str,
    },
    /// The field is finite but outside its accepted range.
    OutOfRange {
        /// Name of the field.
        field: &'static str,
    },
}

impl fmt::Display for CalibError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonFinite { field } => write!(f, "camera field `{field}` is not a finite number"),
            Self::OutOfRange { field } => write!(f, "camera field `{field}` is out of range"),
        }
    }
}

impl std::error::Error for CalibError {}

/// Checks that `value` is finite and within `range`.
fn check(
    field: &'static str,
    value: f32,
    in_range: impl Fn(f32) -> bool,
) -> Result<(), CalibError> {
    if !value.is_finite() {
        Err(CalibError::NonFinite { field })
    } else if !in_range(value) {
        Err(CalibError::OutOfRange { field })
    } else {
        Ok(())
    }
}

/// `Some(p)` when both coordinates are finite.
fn finite(p: [f32; 2]) -> Option<[f32; 2]> {
    p.iter().all(|v| v.is_finite()).then_some(p)
}

/// Camera intrinsics and mounting.
///
/// Ground frame: the camera sits at the origin at `height_m` above the ground, +y is the camera's
/// horizontal heading and +x is to its right. Image frame: pixels, x right, y down.
///
/// The fields are public for convenience; build with [`PinholeCamera::new`] or call
/// [`PinholeCamera::validate`] on a literal. Both projections return `None` for a camera that
/// fails validation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PinholeCamera {
    /// Focal length in pixels.
    pub f_px: f32,
    /// Principal point x in pixels.
    pub cx: f32,
    /// Principal point y in pixels.
    pub cy: f32,
    /// First radial distortion coefficient.
    pub k1: f32,
    /// Second radial distortion coefficient.
    pub k2: f32,
    /// Height of the camera above the ground in metres.
    pub height_m: f32,
    /// Downward pitch of the optical axis from horizontal in radians.
    pub tilt_rad: f32,
    /// Rotation about the optical axis in radians.
    pub roll_rad: f32,
}

impl PinholeCamera {
    /// Builds a camera from its focal length, principal point `[cx, cy]`, distortion `[k1, k2]`,
    /// mounting height, tilt and roll, rejecting anything [`PinholeCamera::validate`] rejects.
    pub fn new(
        f_px: f32,
        principal: [f32; 2],
        distortion: [f32; 2],
        height_m: f32,
        tilt_rad: f32,
        roll_rad: f32,
    ) -> Result<Self, CalibError> {
        let cam = Self {
            f_px,
            cx: principal[0],
            cy: principal[1],
            k1: distortion[0],
            k2: distortion[1],
            height_m,
            tilt_rad,
            roll_rad,
        };
        cam.validate()?;
        Ok(cam)
    }

    /// Checks every field: all finite, `f_px` and `height_m` positive, `|tilt_rad|` at most
    /// [`MAX_TILT_RAD`], `|roll_rad|` at most [`MAX_ROLL_RAD`], `|k1|` and `|k2|` at most
    /// [`MAX_DISTORTION`].
    pub fn validate(&self) -> Result<(), CalibError> {
        check("f_px", self.f_px, |v| v > 0.0)?;
        check("cx", self.cx, |_| true)?;
        check("cy", self.cy, |_| true)?;
        check("k1", self.k1, |v| v.abs() <= MAX_DISTORTION)?;
        check("k2", self.k2, |v| v.abs() <= MAX_DISTORTION)?;
        check("height_m", self.height_m, |v| v > 0.0)?;
        check("tilt_rad", self.tilt_rad, |v| v.abs() <= MAX_TILT_RAD)?;
        check("roll_rad", self.roll_rad, |v| v.abs() <= MAX_ROLL_RAD)
    }

    /// Normalised image coordinates (distorted) of a pixel.
    fn normalise(&self, px: [f32; 2]) -> [f32; 2] {
        [(px[0] - self.cx) / self.f_px, (px[1] - self.cy) / self.f_px]
    }

    /// Pixel of normalised image coordinates.
    fn denormalise(&self, n: [f32; 2]) -> [f32; 2] {
        [n[0] * self.f_px + self.cx, n[1] * self.f_px + self.cy]
    }

    /// Radial scale factor `1 + k1 r^2 + k2 r^4` for a normalised point.
    fn radial(&self, n: [f32; 2]) -> f32 {
        let r2 = n[0] * n[0] + n[1] * n[1];
        1.0 + r2 * (self.k1 + self.k2 * r2)
    }

    /// Removes lens distortion from a pixel (fixed-point iteration).
    pub fn undistort(&self, px: [f32; 2]) -> [f32; 2] {
        let d = self.normalise(px);
        let mut u = d;
        for _ in 0..UNDISTORT_STEPS {
            let s = self.radial(u);
            u = [d[0] / s, d[1] / s];
        }
        self.denormalise(u)
    }

    /// Applies lens distortion to an ideal (pinhole) pixel.
    pub fn distort(&self, px: [f32; 2]) -> [f32; 2] {
        let u = self.normalise(px);
        let s = self.radial(u);
        self.denormalise([u[0] * s, u[1] * s])
    }

    /// Ground point (metres, ground frame) under a pixel; `None` at or above the horizon, for a
    /// non-finite pixel or result, or for an invalid camera.
    pub fn image_to_ground(&self, px: [f32; 2]) -> Option<[f32; 2]> {
        self.validate().ok()?;
        finite(px)?;
        let u = self.normalise(self.undistort(px));
        let (sin_r, cos_r) = self.roll_rad.sin_cos();
        let (x, y) = (u[0] * cos_r - u[1] * sin_r, u[0] * sin_r + u[1] * cos_r);
        let (sin_t, cos_t) = self.tilt_rad.sin_cos();
        let down = y * cos_t + sin_t;
        if down <= MIN_DEPTH {
            return None;
        }
        let t = self.height_m / down;
        finite([t * x, t * (cos_t - y * sin_t)])
    }

    /// Pixel (distorted) showing a ground point; `None` when it is behind the camera, for a
    /// non-finite point or result, or for an invalid camera.
    pub fn ground_to_image(&self, g: [f32; 2]) -> Option<[f32; 2]> {
        self.validate().ok()?;
        finite(g)?;
        let (sin_t, cos_t) = self.tilt_rad.sin_cos();
        let depth = g[1] * cos_t + self.height_m * sin_t;
        if depth <= MIN_DEPTH {
            return None;
        }
        let (x, y) = (g[0] / depth, (self.height_m * cos_t - g[1] * sin_t) / depth);
        let (sin_r, cos_r) = self.roll_rad.sin_cos();
        let ideal = [x * cos_r + y * sin_r, -x * sin_r + y * cos_r];
        finite(self.distort(self.denormalise(ideal)))
    }

    /// Ground distance error in metres caused by one pixel of error at `range_m`: `R^2 / (f h)`.
    pub fn range_error_per_px_m(&self, range_m: f32) -> f32 {
        range_m * range_m / (self.f_px * self.height_m)
    }
}

#[cfg(test)]
mod tests;
