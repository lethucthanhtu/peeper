//! The latest appearance of each live track on one camera, held until the engine takes it when
//! the track ends. Bounded and aged like the engine's own store; RAM only, never logged.

use std::collections::HashMap;
use std::time::Instant;

use camdeck_sitemap::{Hist, RETENTION, TrackId};

/// Most histograms held per camera, as many as one tracker holds tracks.
pub(super) const MAX_HISTS: usize = 64;

/// Histograms by track, each with the time it was taken.
#[derive(Default)]
pub(super) struct TrackHists {
    map: HashMap<TrackId, (Hist, Instant)>,
}

impl TrackHists {
    /// Keep `h` as `track`'s appearance at `t`; when full, the oldest histogram makes room.
    pub(super) fn insert(&mut self, track: TrackId, h: Hist, t: Instant) {
        if !self.map.contains_key(&track) && self.map.len() >= MAX_HISTS {
            let oldest = self
                .map
                .iter()
                .min_by_key(|(_, (_, at))| *at)
                .map(|(id, _)| *id);
            if let Some(id) = oldest {
                self.map.remove(&id);
            }
        }
        self.map.insert(track, (h, t));
    }

    /// `track`'s appearance, if one was taken.
    pub(super) fn get(&self, track: &TrackId) -> Option<&Hist> {
        self.map.get(track).map(|(h, _)| h)
    }

    /// Take `track`'s appearance out.
    pub(super) fn remove(&mut self, track: &TrackId) -> Option<Hist> {
        self.map.remove(track).map(|(h, _)| h)
    }

    /// Keep only the tracks for which `live` holds.
    pub(super) fn retain_live(&mut self, live: impl Fn(&TrackId) -> bool) {
        self.map.retain(|id, _| live(id));
    }

    /// Drop histograms taken more than [`RETENTION`] before `t`.
    pub(super) fn expire(&mut self, t: Instant) {
        self.map
            .retain(|_, (_, at)| t.saturating_duration_since(*at) <= RETENTION);
    }

    pub(super) fn next_expiry(&self, now: Instant) -> Option<std::time::Duration> {
        self.map
            .values()
            .map(|(_, at)| RETENTION.saturating_sub(now.saturating_duration_since(*at)))
            .filter(|remaining| !remaining.is_zero())
            .min()
    }

    /// Drop everything.
    pub(super) fn clear(&mut self) {
        self.map.clear();
    }

    /// Number of histograms held.
    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.map.len()
    }
}

#[cfg(test)]
mod tests;
