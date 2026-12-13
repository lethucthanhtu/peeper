//! Exposure and sensor noise, the last step of every frame.

use image::RgbImage;

use super::{Light, Shot};

/// Exposure, noise deviation (8-bit levels) and corner loss of a light.
struct Exposure {
    gain: f32,
    noise: f32,
    vignette: f32,
}

fn exposure(light: Light) -> Exposure {
    match light {
        Light::Day => Exposure {
            gain: 1.0,
            noise: 2.0,
            vignette: 0.06,
        },
        Light::Night => Exposure {
            gain: 0.17,
            noise: 5.0,
            vignette: 0.1,
        },
    }
}

/// Scales `frame` by the light's gain and corner loss, then adds seeded noise.
pub(super) fn expose(frame: &mut RgbImage, shot: &Shot) {
    let e = exposure(shot.light);
    let mut rng = fastrand::Rng::with_seed(shot.seed ^ shot.yaw_deg.to_bits().rotate_left(17));
    let (w, h) = (frame.width() as f32, frame.height() as f32);
    let corner = (w * w + h * h).sqrt() / 2.0;
    for (x, y, px) in frame.enumerate_pixels_mut() {
        let (dx, dy) = (x as f32 + 0.5 - w / 2.0, y as f32 + 0.5 - h / 2.0);
        let falloff = 1.0 - e.vignette * ((dx * dx + dy * dy).sqrt() / corner).powi(2);
        for v in &mut px.0 {
            let lit = f32::from(*v) * e.gain * falloff + gaussian(&mut rng) * e.noise;
            *v = lit.clamp(0.0, 255.0) as u8;
        }
    }
}

/// Approximately normal noise (sum of uniforms), mean 0, deviation 1.
fn gaussian(rng: &mut fastrand::Rng) -> f32 {
    (0..4).map(|_| rng.f32()).sum::<f32>() * 1.732 - 3.464
}
