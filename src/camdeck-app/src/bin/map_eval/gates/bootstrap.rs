//! One-sided 95% percentile bootstrap bound with a fixed-seed generator, so a gate run gives
//! the same bound every time (ADR-0078 section 5a).

/// Resamples per bound.
pub const RESAMPLES: usize = 2000;
/// Seed of the resampling generator; fixed so the bound never changes between runs.
const SEED: u64 = 0x5EED_0078_B007_57A9;
/// One-sided level: the bound leaves this share of the resampled statistics outside it.
const TAIL: f64 = 0.05;

/// Which side of the statistic a gate bounds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// The lower bound, for a rate that must be high enough.
    Lower,
    /// The upper bound, for an error that must be small enough.
    Upper,
}

/// A small xorshift generator; the gates need no crate for it.
struct Rng(u64);

impl Rng {
    fn index(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

/// The one-sided 95% bound of `stat` over `n` items, resampled [`RESAMPLES`] times with
/// replacement. `stat` reads the items through the resampled indices. `None` for no items.
pub fn bound(n: usize, side: Side, stat: impl Fn(&[usize]) -> f64) -> Option<f64> {
    if n == 0 {
        return None;
    }
    let mut rng = Rng(SEED);
    let mut picks = vec![0; n];
    let mut stats: Vec<f64> = (0..RESAMPLES)
        .map(|_| {
            for p in &mut picks {
                *p = rng.index(n);
            }
            stat(&picks)
        })
        .collect();
    stats.sort_by(f64::total_cmp);
    let k = (TAIL * RESAMPLES as f64) as usize;
    Some(match side {
        Side::Lower => stats[k],
        Side::Upper => stats[RESAMPLES - 1 - k],
    })
}
