//! Short-lived appearance histograms, used only to break a tie between two equally plausible
//! stories. RAM only: neither [`Hist`] nor [`AppearanceStore`] can be serialised or debug-printed.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::{RETENTION, tracker::TrackId};

/// Samples per axis when building a histogram.
const SAMPLES: usize = 32;
/// Most histograms kept; beyond it the oldest is dropped.
pub const MAX_ENTRIES: usize = 64;

/// A 4x4x4 RGB colour histogram of one detection, normalised to sum 1.
///
/// Deliberately implements neither `Serialize` nor `Debug` (see the crate privacy rules).
#[derive(Clone, PartialEq)]
pub struct Hist {
    bins: [f32; 64],
}

impl Hist {
    /// Build a histogram from the `rect` (`[x0, y0, x1, y1]`, normalised 0..1) of a BGRA frame
    /// of `width` x `height` pixels with `stride` bytes per row. `None` when the frame or the
    /// rectangle is unusable.
    pub fn from_bgra(
        data: &[u8],
        width: u32,
        height: u32,
        stride: usize,
        rect: [f32; 4],
    ) -> Option<Hist> {
        if width == 0 || height == 0 || stride < width as usize * 4 {
            return None;
        }
        let (w, h) = (width as usize, height as usize);
        if data.len() < stride * (h - 1) + w * 4 || !rect.iter().all(|v| v.is_finite()) {
            return None;
        }
        let px = |v: f32, n: usize| (v.clamp(0.0, 1.0) * n as f32).round() as usize;
        let (x0, x1) = (px(rect[0], w), px(rect[2], w));
        let (y0, y1) = (px(rect[1], h), px(rect[3], h));
        if x1 <= x0 || y1 <= y0 {
            return None;
        }
        let (sx, sy) = (((x1 - x0) / SAMPLES).max(1), ((y1 - y0) / SAMPLES).max(1));
        let mut bins = [0.0f32; 64];
        let mut n = 0.0f32;
        for y in (y0..y1).step_by(sy) {
            for x in (x0..x1).step_by(sx) {
                let o = y * stride + x * 4;
                let (b, g, r) = (data[o] >> 6, data[o + 1] >> 6, data[o + 2] >> 6);
                bins[usize::from(r) << 4 | usize::from(g) << 2 | usize::from(b)] += 1.0;
                n += 1.0;
            }
        }
        for v in &mut bins {
            *v /= n;
        }
        Some(Hist { bins })
    }

    /// Bhattacharyya coefficient with `other`: 1 for identical histograms, 0 for disjoint ones.
    pub(crate) fn similarity(&self, other: &Hist) -> f32 {
        self.bins
            .iter()
            .zip(&other.bins)
            .map(|(a, b)| (a * b).sqrt())
            .sum()
    }
}

/// Appearance histograms by track, wiped after the retention time.
pub struct AppearanceStore {
    /// When `false`, [`AppearanceStore::put`] stores nothing and [`AppearanceStore::get`]
    /// returns nothing.
    pub enabled: bool,
    entries: HashMap<TrackId, (Hist, Instant)>,
}

impl AppearanceStore {
    /// An empty, enabled store.
    pub fn new() -> Self {
        Self {
            enabled: true,
            entries: HashMap::new(),
        }
    }

    /// Remember `h` for track `id`, seen at `t`. Does nothing when disabled.
    pub fn put(&mut self, id: TrackId, h: Hist, t: Instant) {
        if !self.enabled {
            return;
        }
        if !self.entries.contains_key(&id) && self.entries.len() >= MAX_ENTRIES {
            let oldest = self
                .entries
                .iter()
                .min_by_key(|(_, (_, at))| *at)
                .map(|(k, _)| *k);
            if let Some(k) = oldest {
                self.entries.remove(&k);
            }
        }
        self.entries.insert(id, (h, t));
    }

    /// The histogram of track `id`, `None` when unknown or disabled.
    pub fn get(&self, id: TrackId) -> Option<&Hist> {
        if !self.enabled {
            return None;
        }
        self.entries.get(&id).map(|(h, _)| h)
    }

    /// Drop everything stored more than `d` before `now`.
    pub fn wipe_older_than(&mut self, now: Instant, d: Duration) {
        self.entries
            .retain(|_, (_, at)| now.saturating_duration_since(*at) < d);
    }

    /// Delay until the next histogram expires.
    pub fn next_expiry(&self, now: Instant) -> Option<Duration> {
        self.entries
            .values()
            .map(|(_, at)| RETENTION.saturating_sub(now.saturating_duration_since(*at)))
            .filter(|remaining| !remaining.is_zero())
            .min()
    }

    /// Drop everything.
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Number of stored histograms.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether nothing is stored.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

impl Default for AppearanceStore {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RETENTION;

    /// A `w` x `h` BGRA frame of one colour (given as r, g, b).
    fn solid(r: u8, g: u8, b: u8, w: u32, h: u32) -> Vec<u8> {
        (0..w * h).flat_map(|_| [b, g, r, 255]).collect()
    }

    fn hist(r: u8, g: u8, b: u8) -> Hist {
        let d = solid(r, g, b, 16, 16);
        Hist::from_bgra(&d, 16, 16, 64, [0.0, 0.0, 1.0, 1.0]).unwrap()
    }

    #[test]
    fn appearance_never_serialises_or_debugs() {
        static_assertions::assert_not_impl_any!(Hist: serde::Serialize, std::fmt::Debug);
        static_assertions::assert_not_impl_any!(AppearanceStore: serde::Serialize, std::fmt::Debug);
    }

    #[test]
    fn appearance_wiped_after_10_min() {
        let t0 = Instant::now();
        let mut s = AppearanceStore::new();
        let id = TrackId::fresh();
        s.put(id, hist(200, 10, 10), t0);
        s.wipe_older_than(t0 + Duration::from_secs(599), RETENTION);
        assert!(s.get(id).is_some());
        s.wipe_older_than(t0 + RETENTION, RETENTION);
        assert!(s.get(id).is_none());
        assert!(s.is_empty());
    }

    #[test]
    fn next_expiry_is_bounded_and_hits_the_exact_boundary() {
        let t0 = Instant::now();
        let mut s = AppearanceStore::new();
        s.put(TrackId::fresh(), hist(200, 10, 10), t0);

        let delay = s
            .next_expiry(t0 + RETENTION - Duration::from_secs(1))
            .expect("appearance has one retained entry");
        assert!(delay > Duration::from_millis(1) && delay <= Duration::from_secs(1));
        assert_eq!(delay, Duration::from_secs(1));
        assert_eq!(s.next_expiry(t0 + RETENTION), None);
    }

    #[test]
    fn disabled_store_keeps_nothing() {
        let mut s = AppearanceStore::new();
        s.enabled = false;
        let id = TrackId::fresh();
        s.put(id, hist(200, 10, 10), Instant::now());
        s.enabled = true;
        assert!(s.get(id).is_none());
        s.put(id, hist(200, 10, 10), Instant::now());
        s.enabled = false;
        assert!(s.get(id).is_none());
    }

    #[test]
    fn clear_drops_everything() {
        let mut s = AppearanceStore::new();
        s.put(TrackId::fresh(), hist(1, 2, 3), Instant::now());
        s.clear();
        assert!(s.is_empty());
    }

    #[test]
    fn store_size_is_bounded() {
        let t0 = Instant::now();
        let mut s = AppearanceStore::new();
        for i in 0..200u64 {
            s.put(
                TrackId::fresh(),
                hist(9, 9, 9),
                t0 + Duration::from_millis(i),
            );
        }
        assert!(s.len() <= MAX_ENTRIES);
    }

    #[test]
    fn similar_colours_score_high_and_different_low() {
        let red = hist(220, 20, 20);
        assert!(red.similarity(&hist(215, 25, 18)) > 0.99);
        assert!(red.similarity(&hist(20, 20, 220)) < 0.01);
        assert!((red.similarity(&red) - 1.0).abs() < 1e-4);
    }

    #[test]
    fn rect_selects_the_region() {
        // Left half red, right half blue.
        let (w, h) = (16u32, 16u32);
        let mut d = Vec::new();
        for _ in 0..h {
            for x in 0..w {
                d.extend_from_slice(if x < w / 2 {
                    &[20, 20, 220, 255]
                } else {
                    &[220, 20, 20, 255]
                });
            }
        }
        let left = Hist::from_bgra(&d, w, h, 64, [0.0, 0.0, 0.5, 1.0]).unwrap();
        assert!(left.similarity(&hist(220, 20, 20)) > 0.99);
    }

    #[test]
    fn unusable_input_gives_none() {
        let d = solid(1, 2, 3, 8, 8);
        let full = [0.0, 0.0, 1.0, 1.0];
        assert!(Hist::from_bgra(&d, 0, 8, 32, full).is_none());
        assert!(
            Hist::from_bgra(&d, 8, 8, 16, full).is_none(),
            "stride below row size"
        );
        assert!(
            Hist::from_bgra(&d[..100], 8, 8, 32, full).is_none(),
            "short data"
        );
        assert!(
            Hist::from_bgra(&d, 8, 8, 32, [0.5, 0.5, 0.5, 0.9]).is_none(),
            "empty rect"
        );
        assert!(Hist::from_bgra(&d, 8, 8, 32, [f32::NAN, 0.0, 1.0, 1.0]).is_none());
    }
}
