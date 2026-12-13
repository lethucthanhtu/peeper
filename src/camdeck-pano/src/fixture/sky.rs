//! A smooth blue sky with faint seeded clouds.

use std::f64::consts::TAU;

/// Sky colour at the zenith and at the horizon, 8-bit RGB.
const ZENITH: [f32; 3] = [80.0, 140.0, 235.0];
const HORIZON: [f32; 3] = [175.0, 210.0, 245.0];
/// How far above the horizon the zenith colour is reached, in degrees.
const ZENITH_DEG: f64 = 60.0;
/// The most a cloud whitens the sky.
const CLOUD_MAX: f32 = 0.35;

/// Sky colours by direction; the clouds are fixed by the seed.
pub(super) struct Sky {
    phase: [f64; 3],
}

impl Sky {
    /// The sky of `seed`.
    pub(super) fn new(seed: u64) -> Self {
        let mut rng = fastrand::Rng::with_seed(seed ^ 0x0005_C1E5);
        Self {
            phase: [rng.f64() * TAU, rng.f64() * TAU, rng.f64() * TAU],
        }
    }

    /// The colour looking along `(yaw, pitch)` degrees, pitch above the horizon.
    pub(super) fn color(&self, yaw_deg: f64, pitch_deg: f64) -> [f32; 3] {
        let t = (pitch_deg / ZENITH_DEG).clamp(0.0, 1.0) as f32;
        let (yaw, pitch) = (yaw_deg.to_radians(), pitch_deg.to_radians());
        let wave = (yaw * 3.0 + self.phase[0] + 2.0 * (pitch * 6.0 + self.phase[1]).sin()).sin()
            + (yaw * 7.0 - self.phase[2] + (pitch * 9.0).cos()).sin() * 0.5;
        let cloud = ((wave as f32 / 1.5 + 1.0) / 2.0 - 0.55).max(0.0) / 0.45 * CLOUD_MAX;
        std::array::from_fn(|i| {
            let blue = HORIZON[i] + (ZENITH[i] - HORIZON[i]) * t;
            blue + (255.0 - blue) * cloud
        })
    }
}
