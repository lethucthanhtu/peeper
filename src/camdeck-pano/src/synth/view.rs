//! The rectilinear view renderer: what a camera pointing at `pose` sees of a [`Panorama`].

use image::{Rgb, RgbImage};

use super::Panorama;
use crate::geom::frame::angles_of;
use crate::geom::mat3::mul_vec;
use crate::geom::{FrameGeometry, Pose};

/// Sensor and lens imperfections to add to a rendered view.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewOptions {
    /// Standard deviation of additive Gaussian-like noise, in 8-bit levels.
    pub noise_sigma: f32,
    /// Brightness loss at the frame corners, `0` (none) to `1` (black corners).
    pub vignette: f32,
    /// Exposure multiplier, `1` for none.
    pub gain: f32,
    /// Seed of the noise.
    pub seed: u64,
}

impl Default for ViewOptions {
    fn default() -> Self {
        Self {
            noise_sigma: 0.0,
            vignette: 0.0,
            gain: 1.0,
            seed: 0,
        }
    }
}

/// Renders the view with bilinear sampling.
pub fn render_view(
    pano: &Panorama,
    pose: &Pose,
    geo: &FrameGeometry,
    opts: &ViewOptions,
) -> RgbImage {
    let rot = pose.rotation();
    let (w, h) = (f64::from(geo.width), f64::from(geo.height));
    let corner = (w * w + h * h).sqrt() / 2.0;
    let mut rng = fastrand::Rng::with_seed(opts.seed);
    RgbImage::from_fn(geo.width, geo.height, |x, y| {
        let (dx, dy) = (f64::from(x) + 0.5 - w / 2.0, f64::from(y) + 0.5 - h / 2.0);
        let (yaw, pitch) = angles_of(mul_vec(&rot, [dx, dy, geo.focal_px]));
        let falloff = 1.0 - opts.vignette * ((dx * dx + dy * dy).sqrt() / corner).powi(2) as f32;
        let px = pano.sample(yaw, pitch);
        Rgb(px.map(|v| {
            let noise = if opts.noise_sigma > 0.0 {
                gaussian(&mut rng) * opts.noise_sigma
            } else {
                0.0
            };
            (v * opts.gain * falloff + noise).clamp(0.0, 255.0) as u8
        }))
    })
}

/// Approximately normal noise (sum of uniforms), mean 0, deviation 1.
fn gaussian(rng: &mut fastrand::Rng) -> f32 {
    (0..4).map(|_| rng.f32()).sum::<f32>() * 1.732 - 3.464
}

#[cfg(test)]
mod tests;
