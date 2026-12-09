//! A small deterministic noise source for the calibration inputs (the synthetic frame is
//! noise-free; the generator says to add noise and outliers in the caller).

use crate::scenario::IMAGE_PX;

/// Half-width of the uniform pixel noise added to every extracted point.
pub const PIXEL_NOISE_PX: f32 = 1.5;
/// One in this many poles is replaced by a random segment.
pub const POLE_OUTLIER_EVERY: usize = 5;
/// One in this many people gets a head that is far off (a merged or clipped box).
pub const PERSON_OUTLIER_EVERY: usize = 6;

/// SplitMix64, enough for a repeatable test signal.
pub struct Noise(u64);

impl Noise {
    /// A generator for `seed`.
    pub fn new(seed: u64) -> Self {
        Self(seed ^ 0x9E37_79B9_7F4A_7C15)
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in `[lo, hi)`.
    pub fn range(&mut self, lo: f32, hi: f32) -> f32 {
        let unit = (self.next() >> 40) as f32 / (1u64 << 24) as f32;
        lo + (hi - lo) * unit
    }

    /// `p` moved by up to [`PIXEL_NOISE_PX`] on each axis.
    pub fn jitter(&mut self, p: [f32; 2]) -> [f32; 2] {
        [
            p[0] + self.range(-PIXEL_NOISE_PX, PIXEL_NOISE_PX),
            p[1] + self.range(-PIXEL_NOISE_PX, PIXEL_NOISE_PX),
        ]
    }

    /// A random point inside the image.
    pub fn point(&mut self) -> [f32; 2] {
        [self.range(0.0, IMAGE_PX[0]), self.range(0.0, IMAGE_PX[1])]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_seed_same_numbers_and_range_holds() {
        let (mut a, mut b) = (Noise::new(3), Noise::new(3));
        for _ in 0..50 {
            let x = a.range(-2.0, 5.0);
            assert_eq!(x, b.range(-2.0, 5.0));
            assert!((-2.0..5.0).contains(&x));
        }
    }
}
