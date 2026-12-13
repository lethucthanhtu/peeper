//! The outdoor frame: textured ground from the synthetic panorama under a blue sky.

use image::{Rgb, RgbImage};

use super::FRAME_SIZE;
use super::sky::Sky;
use crate::geom::frame::angles_of;
use crate::geom::mat3::mul_vec;
use crate::geom::{FrameGeometry, Pose};
use crate::synth::{Panorama, ViewOptions, render_view};

/// Horizontal field of view of the fixture camera, in degrees.
const HFOV_DEG: f64 = 70.0;
/// The camera looks this far below the horizon, so the horizon sits in the upper part.
const TILT_DEG: f64 = -10.0;
/// Panorama size: small enough to be quick, large enough to be textured.
const PANO_SIZE: (u32, u32) = (1200, 600);

/// Renders the outdoor scene at gain 1 and without noise; the sensor stage comes later.
pub(super) fn outdoor(seed: u64, yaw_deg: f64) -> RgbImage {
    let pano = Panorama::generate(seed, PANO_SIZE.0, PANO_SIZE.1);
    let geo = FrameGeometry::from_hfov(FRAME_SIZE.0, FRAME_SIZE.1, HFOV_DEG);
    let pose = Pose::new(yaw_deg, TILT_DEG);
    let mut frame = render_view(&pano, &pose, &geo, &ViewOptions::default());
    let sky = Sky::new(seed);
    let rot = pose.rotation();
    let (w, h) = (f64::from(geo.width), f64::from(geo.height));
    for (x, y, px) in frame.enumerate_pixels_mut() {
        let (dx, dy) = (f64::from(x) + 0.5 - w / 2.0, f64::from(y) + 0.5 - h / 2.0);
        let (yaw, pitch) = angles_of(mul_vec(&rot, [dx, dy, geo.focal_px]));
        if pitch > 0.0 {
            *px = Rgb(sky.color(yaw, pitch).map(|v| v.clamp(0.0, 255.0) as u8));
        }
    }
    frame
}
