//! One-sided 95% percentile cluster bootstrap bound with a fixed-seed generator, so a gate run
//! gives the same bound every time (ADR-0078 section 5a). The replicates of one camera share its
//! truth, so the bootstrap resamples whole clusters (one per camera of a yard), not single
//! values; a value with no camera grouping is its own cluster.

use std::collections::BTreeMap;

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

/// The indices of `ids` grouped by id, in ascending id order.
pub fn groups(ids: &[u64]) -> Vec<Vec<usize>> {
    let mut by_id: BTreeMap<u64, Vec<usize>> = BTreeMap::new();
    for (i, &id) in ids.iter().enumerate() {
        by_id.entry(id).or_default().push(i);
    }
    by_id.into_values().collect()
}

/// `n` clusters of one index each: plain case resampling.
#[cfg(test)]
pub fn singletons(n: usize) -> Vec<Vec<usize>> {
    (0..n).map(|i| vec![i]).collect()
}

/// The one-sided 95% bound of `stat` over `clusters` of item indices, resampled [`RESAMPLES`]
/// times with replacement of whole clusters. `stat` reads the items through the indices of the
/// resampled clusters. `None` for no clusters.
pub fn bound(clusters: &[Vec<usize>], side: Side, stat: impl Fn(&[usize]) -> f64) -> Option<f64> {
    let n = clusters.len();
    if n == 0 {
        return None;
    }
    let mut rng = Rng(SEED);
    let mut picks = Vec::new();
    let mut stats: Vec<f64> = (0..RESAMPLES)
        .map(|_| {
            picks.clear();
            for _ in 0..n {
                picks.extend_from_slice(&clusters[rng.index(n)]);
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
