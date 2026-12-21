//! Transit-time statistics per ordered zone pair: how long people take from exit zone A to
//! entry zone B, as plain histograms (no timestamps, no per-person rows).

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::zones::{MAX_VIEWS, MAX_ZONES_PER_VIEW, ZoneId};

/// Transits needed before a zone pair is trusted.
pub const LEARN_N: u32 = 20;

/// Number of 1 s bins; longer transits are not learned.
const BINS: usize = 300;
/// Most zone pairs kept.
const MAX_PAIRS: usize = 256;
/// Most exit zones counted: every zone the learner can hold.
pub(crate) const MAX_EXITS: usize = MAX_VIEWS * MAX_ZONES_PER_VIEW;
/// Seconds added to p95 to get the overdue point.
const OVERDUE_MARGIN_S: f32 = 5.0;

/// What is known about one ordered zone pair.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum PairState {
    /// Not enough transits yet: `k` seen of `n` needed.
    Learning {
        /// Transits seen so far.
        k: u32,
        /// Transits needed.
        n: u32,
    },
    /// Enough transits to give a window.
    Ready {
        /// 10th and 90th percentile of the transit time, seconds.
        window_s: (f32, f32),
        /// After this many seconds without an arrival the person is overdue (p95 plus 5 s).
        overdue_after_s: f32,
        /// Share of the people leaving A that arrived at B, 0..1.
        share: f32,
    },
}

/// The learned histogram of one pair, for storage. Holds counts per whole second only.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct TransitStats {
    /// Exit zone.
    pub a: ZoneId,
    /// Entry zone.
    pub b: ZoneId,
    /// Transits per 1 s bin (bin `i` is `i..i+1` seconds), trailing zero bins trimmed.
    pub bins: Vec<u32>,
    /// Total transits.
    pub count: u32,
}

/// Transit statistics for all zone pairs.
#[derive(Default)]
pub struct TransitModel {
    pairs: HashMap<(ZoneId, ZoneId), Vec<u32>>,
    exits: HashMap<ZoneId, u32>,
}

impl TransitModel {
    /// An empty model.
    pub fn new() -> Self {
        Self::default()
    }

    /// A track ended in exit zone `a` (whether or not it was seen again).
    pub fn exit(&mut self, a: ZoneId) {
        if !self.exits.contains_key(&a) && self.exits.len() >= MAX_EXITS {
            return;
        }
        let n = self.exits.entry(a).or_insert(0);
        *n = n.saturating_add(1);
    }

    /// Drops every pair and exit count that touches a zone in `gone`, so a view that stopped
    /// reporting takes its routes with it.
    pub fn forget(&mut self, gone: &[ZoneId]) {
        if gone.is_empty() {
            return;
        }
        self.pairs
            .retain(|(a, b), _| !gone.contains(a) && !gone.contains(b));
        self.exits.retain(|z, _| !gone.contains(z));
    }

    /// A person left `a` and showed up in `b` after `seconds`. Times outside `0..300` s and
    /// non-finite values are ignored.
    pub fn learn(&mut self, a: ZoneId, b: ZoneId, seconds: f32) {
        if !seconds.is_finite() || !(0.0..BINS as f32).contains(&seconds) {
            return;
        }
        if !self.pairs.contains_key(&(a, b)) && self.pairs.len() >= MAX_PAIRS {
            return;
        }
        let bins = self.pairs.entry((a, b)).or_insert_with(|| vec![0; BINS]);
        let i = seconds as usize;
        bins[i] = bins[i].saturating_add(1);
    }

    /// State of the pair `a` to `b`.
    pub fn state(&self, a: ZoneId, b: ZoneId) -> PairState {
        let Some(bins) = self.pairs.get(&(a, b)) else {
            return PairState::Learning { k: 0, n: LEARN_N };
        };
        let k = total(bins);
        if k < LEARN_N {
            return PairState::Learning { k, n: LEARN_N };
        }
        let from_a: u32 = self
            .pairs
            .iter()
            .filter(|((x, _), _)| *x == a)
            .map(|(_, v)| total(v))
            .sum();
        let denom = self.exits.get(&a).copied().unwrap_or(0).max(from_a).max(1);
        PairState::Ready {
            window_s: (percentile(bins, k, 0.10), percentile(bins, k, 0.90)),
            overdue_after_s: percentile(bins, k, 0.95) + OVERDUE_MARGIN_S,
            share: (k as f32 / denom as f32).min(1.0),
        }
    }

    /// Every zone with at least one transit from `a`, with its state, ordered by zone id.
    pub fn routes_from(&self, a: ZoneId) -> Vec<(ZoneId, PairState)> {
        let mut out: Vec<(ZoneId, PairState)> = self
            .pairs
            .iter()
            .filter(|((x, _), v)| *x == a && total(v) > 0)
            .map(|((_, b), _)| (*b, self.state(a, *b)))
            .collect();
        out.sort_by_key(|(b, _)| *b);
        out
    }

    /// Progress of the best pair from `a`, `0..=LEARN_N`.
    pub fn learning_progress(&self, a: ZoneId) -> u32 {
        let best = self
            .pairs
            .iter()
            .filter(|((x, _), _)| *x == a)
            .map(|(_, v)| total(v))
            .max();
        best.unwrap_or(0).min(LEARN_N)
    }

    /// Share of transits `a` to `b` that took longer than `seconds`; 1.0 with no data.
    pub fn survival(&self, a: ZoneId, b: ZoneId, seconds: f32) -> f32 {
        let Some(bins) = self.pairs.get(&(a, b)) else {
            return 1.0;
        };
        let n = total(bins);
        if n == 0 || seconds.is_nan() || seconds <= 0.0 {
            return 1.0;
        }
        if seconds >= BINS as f32 {
            return 0.0;
        }
        let i = seconds as usize;
        let above: f32 = bins[i + 1..].iter().map(|&c| c as f32).sum();
        let part = bins[i] as f32 * (1.0 - (seconds - i as f32));
        ((above + part) / n as f32).clamp(0.0, 1.0)
    }

    /// The aggregate histograms, for storage, ordered by zone pair.
    pub fn stats(&self) -> Vec<TransitStats> {
        let mut out: Vec<TransitStats> = self
            .pairs
            .iter()
            .filter(|(_, v)| total(v) > 0)
            .map(|(&(a, b), v)| {
                let used = v.iter().rposition(|&c| c > 0).map_or(0, |i| i + 1);
                TransitStats {
                    a,
                    b,
                    bins: v[..used].to_vec(),
                    count: total(v),
                }
            })
            .collect();
        out.sort_by_key(|s| (s.a, s.b));
        out
    }
}

fn total(bins: &[u32]) -> u32 {
    bins.iter().fold(0u32, |acc, &c| acc.saturating_add(c))
}

/// The `q` quantile in seconds, interpolating linearly inside the 1 s bin it falls in.
fn percentile(bins: &[u32], n: u32, q: f32) -> f32 {
    let target = q * n as f32;
    let mut before = 0.0f32;
    for (i, &c) in bins.iter().enumerate() {
        let c = c as f32;
        if c > 0.0 && before + c >= target {
            return i as f32 + ((target - before) / c).clamp(0.0, 1.0);
        }
        before += c;
    }
    BINS as f32
}

mod restore;

#[cfg(test)]
mod tests;
