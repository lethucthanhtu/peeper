//! Pinhole camera with radial lens distortion, mounted at a height above flat ground.

/// Fixed-point steps used to invert the lens distortion.
const UNDISTORT_STEPS: usize = 10;
/// Smallest denominator or depth treated as "in front of the camera / below the horizon".
const MIN_DEPTH: f32 = 1e-6;

/// Camera intrinsics and mounting.
///
/// Ground frame: the camera sits at the origin at `height_m` above the ground, +y is the camera's
/// horizontal heading and +x is to its right. Image frame: pixels, x right, y down.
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

    /// Ground point (metres, ground frame) under a pixel; `None` at or above the horizon.
    pub fn image_to_ground(&self, px: [f32; 2]) -> Option<[f32; 2]> {
        let u = self.normalise(self.undistort(px));
        let (sin_r, cos_r) = self.roll_rad.sin_cos();
        let (x, y) = (u[0] * cos_r - u[1] * sin_r, u[0] * sin_r + u[1] * cos_r);
        let (sin_t, cos_t) = self.tilt_rad.sin_cos();
        let down = y * cos_t + sin_t;
        if down <= MIN_DEPTH {
            return None;
        }
        let t = self.height_m / down;
        Some([t * x, t * (cos_t - y * sin_t)])
    }

    /// Pixel (distorted) showing a ground point; `None` when it is behind the camera.
    pub fn ground_to_image(&self, g: [f32; 2]) -> Option<[f32; 2]> {
        let (sin_t, cos_t) = self.tilt_rad.sin_cos();
        let depth = g[1] * cos_t + self.height_m * sin_t;
        if depth <= MIN_DEPTH {
            return None;
        }
        let (x, y) = (g[0] / depth, (self.height_m * cos_t - g[1] * sin_t) / depth);
        let (sin_r, cos_r) = self.roll_rad.sin_cos();
        let ideal = [x * cos_r + y * sin_r, -x * sin_r + y * cos_r];
        Some(self.distort(self.denormalise(ideal)))
    }

    /// Ground distance error in metres caused by one pixel of error at `range_m`: `R^2 / (f h)`.
    pub fn range_error_per_px_m(&self, range_m: f32) -> f32 {
        range_m * range_m / (self.f_px * self.height_m)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn camera(tilt_deg: f32) -> PinholeCamera {
        PinholeCamera {
            f_px: 1400.0,
            cx: 960.0,
            cy: 540.0,
            k1: -0.2,
            k2: 0.05,
            height_m: 3.0,
            tilt_rad: tilt_deg.to_radians(),
            roll_rad: 0.0,
        }
    }

    /// 5 x 4 grid of pixels spread over the 1920x1080 frame.
    fn frame_points() -> Vec<[f32; 2]> {
        (0..5)
            .flat_map(|i| (0..4).map(move |j| [30.0 + i as f32 * 465.0, 20.0 + j as f32 * 345.0]))
            .collect()
    }

    fn assert_close(a: [f32; 2], b: [f32; 2], tol: f32) {
        assert!(
            (a[0] - b[0]).abs() < tol && (a[1] - b[1]).abs() < tol,
            "{a:?} vs {b:?}"
        );
    }

    #[test]
    fn image_to_ground_roundtrips() {
        let mut cam = camera(30.0);
        for roll in [0.0, 0.05] {
            cam.roll_rad = roll;
            let points = frame_points();
            assert_eq!(points.len(), 20);
            for p in points {
                let g = cam.image_to_ground(p).expect("below the horizon");
                let back = cam.ground_to_image(g).expect("in front of the camera");
                assert_close(back, p, 1e-2);
            }
        }
    }

    #[test]
    fn image_centre_hits_ground_at_height_over_tan_tilt() {
        let g = camera(30.0)
            .image_to_ground([960.0, 540.0])
            .expect("below the horizon");
        assert_close(g, [0.0, 3.0 / 30f32.to_radians().tan()], 1e-3);
    }

    #[test]
    fn distortion_roundtrips() {
        let cam = camera(30.0);
        for p in frame_points() {
            assert_close(cam.undistort(cam.distort(p)), p, 1e-2);
        }
    }

    #[test]
    fn above_horizon_is_none() {
        let cam = camera(5.0);
        assert_eq!(cam.image_to_ground([960.0, 0.0]), None);
        assert!(cam.image_to_ground([960.0, 1079.0]).is_some());
    }

    #[test]
    fn range_error_matches_spec() {
        let cam = camera(30.0);
        let near =
            |got: f32, want: f32| assert!((got - want).abs() <= 0.2 * want, "{got} vs {want}");
        near(cam.range_error_per_px_m(10.0), 0.024);
        near(cam.range_error_per_px_m(25.0), 0.149);
        let detector = PinholeCamera { f_px: 300.0, ..cam };
        near(detector.range_error_per_px_m(25.0), 0.69);
    }
}
