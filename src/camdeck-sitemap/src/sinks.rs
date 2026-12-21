//! Where people go when they never show up on another camera: out of the site, indoors,
//! standing still out of sight, or into an owner-marked blind spot. Counts only; no person, no
//! time of day.

use std::collections::{BTreeMap, HashMap};

use crate::model::SinkCounts;
use crate::transit::MAX_EXITS;
use crate::zones::ZoneId;

/// A foot point closer than this to a frame border, in normalised units, left the frame there.
pub const EDGE: f32 = 0.05;
/// Foot-point speed below this, in normalised image units per second, counts as standing still.
pub const STILL_SPEED: f32 = 0.02;

/// Where a person went after leaving through an exit zone and not being seen again.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Sink {
    /// Walked out of the frame edge.
    LeftSite,
    /// Vanished mid-frame while moving (a door).
    Indoors,
    /// Vanished mid-frame while standing still.
    Still,
    /// Left through an exit that has owner-marked blind spots.
    Blind,
}

impl Sink {
    /// Classify an end at foot point `at` with foot-point `speed` (units per second) from an exit
    /// zone that has blind spots or not. The frame edge wins, then the blind spots, then speed.
    /// A non-finite point is never an edge and a non-finite speed never still.
    pub fn classify(at: [f32; 2], speed: f32, has_blind_spots: bool) -> Self {
        let edge = at.iter().any(|v| *v < EDGE || *v > 1.0 - EDGE);
        if edge {
            Sink::LeftSite
        } else if has_blind_spots {
            Sink::Blind
        } else if speed < STILL_SPEED {
            Sink::Still
        } else {
            Sink::Indoors
        }
    }
}

/// Sink counts per exit zone, bounded by the number of zones the learner can hold.
///
/// `exits` is not kept here: the transit model owns that count.
#[derive(Default)]
pub struct SinkModel {
    zones: HashMap<ZoneId, SinkCounts>,
}

impl SinkModel {
    /// An empty model.
    pub fn new() -> Self {
        Self::default()
    }

    /// Count one person who left through `zone` and went to `sink`.
    pub fn add(&mut self, zone: ZoneId, sink: Sink) {
        if !self.zones.contains_key(&zone) && self.zones.len() >= MAX_EXITS {
            return;
        }
        let c = self.zones.entry(zone).or_default();
        let n = match sink {
            Sink::LeftSite => &mut c.left_site,
            Sink::Indoors => &mut c.indoors,
            Sink::Still => &mut c.still,
            Sink::Blind => &mut c.blind,
        };
        *n = n.saturating_add(1);
    }

    /// The counts of `zone`, all zero when it has none.
    pub fn get(&self, zone: ZoneId) -> SinkCounts {
        self.zones.get(&zone).copied().unwrap_or_default()
    }

    /// Whether nothing is counted.
    pub fn is_empty(&self) -> bool {
        self.zones.is_empty()
    }

    /// Drop the counts of every zone in `gone`.
    pub fn forget(&mut self, gone: &[ZoneId]) {
        self.zones.retain(|z, _| !gone.contains(z));
    }

    /// Drop every count.
    pub fn clear(&mut self) {
        self.zones.clear();
    }

    /// Replace everything with `counts` (at most [`MAX_EXITS`] zones). The `exits` field is
    /// ignored and kept at zero: the transit model owns it.
    pub fn restore(&mut self, counts: impl IntoIterator<Item = (ZoneId, SinkCounts)>) {
        self.zones = counts
            .into_iter()
            .filter(|(_, c)| *c != SinkCounts::default())
            .take(MAX_EXITS)
            .map(|(z, c)| (z, SinkCounts { exits: 0, ..c }))
            .collect();
    }

    /// The counts per zone, ordered by zone id, `exits` zero.
    pub fn counts(&self) -> BTreeMap<ZoneId, SinkCounts> {
        self.zones.iter().map(|(z, c)| (*z, *c)).collect()
    }
}

#[cfg(test)]
mod tests;
