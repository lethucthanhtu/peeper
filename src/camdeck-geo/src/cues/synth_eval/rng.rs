//! Deterministic noise source for the adapter (SplitMix64); the crate takes no `rand`.

/// A seeded stream. The same seed and tag always give the same values.
pub(super) struct Rng(u64);

impl Rng {
    /// A stream for `seed`; `tag` gives each purpose its own independent stream.
    pub(super) fn new(seed: u64, tag: u64) -> Self {
        Self(seed.wrapping_mul(0x2545_F491_4F6C_DD1D) ^ tag)
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform value in `[0, 1)`.
    pub(super) fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }

    /// Uniform value in `[lo, hi)`.
    pub(super) fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.unit()
    }

    /// Uniform index in `0..n` (`n > 0`).
    pub(super) fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    /// `true` with probability one half.
    pub(super) fn coin(&mut self) -> bool {
        self.unit() < 0.5
    }

    /// Normal value with standard deviation `sigma` (Box-Muller).
    pub(super) fn normal(&mut self, sigma: f32) -> f32 {
        let u1 = self.unit().max(1e-7);
        let u2 = self.unit();
        sigma * (-2.0 * u1.ln()).sqrt() * (core::f32::consts::TAU * u2).cos()
    }

    /// `p` moved by independent normal noise of `sigma` metres on each axis.
    pub(super) fn jitter(&mut self, p: [f32; 2], sigma: f32) -> [f32; 2] {
        [p[0] + self.normal(sigma), p[1] + self.normal(sigma)]
    }
}
