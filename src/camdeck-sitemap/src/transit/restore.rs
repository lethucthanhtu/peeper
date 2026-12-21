//! Saving and loading what a [`TransitModel`] learned.

use super::{BINS, MAX_EXITS, MAX_PAIRS, TransitModel, TransitStats, total};
use crate::zones::ZoneId;

impl TransitModel {
    /// How many tracks ended in each exit zone, ordered by zone id, zero counts left out.
    pub fn exit_counts(&self) -> Vec<(ZoneId, u32)> {
        let mut out: Vec<(ZoneId, u32)> = self
            .exits
            .iter()
            .filter(|(_, n)| **n > 0)
            .map(|(z, n)| (*z, *n))
            .collect();
        out.sort_by_key(|(z, _)| *z);
        out
    }

    /// Replace everything with stored `stats` and `exits`.
    ///
    /// The count of a pair is recomputed from its bins. A pair with more than 300 bins or with no
    /// transit is skipped, a pair listed twice is added together, and at most 256 pairs and one
    /// exit count per learnable zone are kept. A zero exit count is not kept.
    pub fn restore(
        &mut self,
        stats: &[TransitStats],
        exits: impl IntoIterator<Item = (ZoneId, u32)>,
    ) {
        self.pairs.clear();
        self.exits.clear();
        for s in stats {
            if s.bins.len() > BINS || total(&s.bins) == 0 {
                continue;
            }
            let key = (s.a, s.b);
            if !self.pairs.contains_key(&key) && self.pairs.len() >= MAX_PAIRS {
                continue;
            }
            let bins = self.pairs.entry(key).or_insert_with(|| vec![0; BINS]);
            for (slot, c) in bins.iter_mut().zip(&s.bins) {
                *slot = slot.saturating_add(*c);
            }
        }
        for (z, n) in exits {
            if n == 0 || (!self.exits.contains_key(&z) && self.exits.len() >= MAX_EXITS) {
                continue;
            }
            let e = self.exits.entry(z).or_insert(0);
            *e = e.saturating_add(n);
        }
    }
}
