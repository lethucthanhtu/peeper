//! Moving what the engine learned to and from `learned.json`, and forgetting it on request.

use std::collections::BTreeSet;
use std::time::Instant;

use super::StoryEngine;
use crate::key::CameraKey;
use crate::model::{LearnedFile, SinkCounts};
use crate::sinks::SinkModel;
use crate::transit::{TransitModel, TransitStats};
use crate::zones::{ZoneId, ZoneLearner};

impl StoryEngine {
    /// The sink counts per exit zone (their `exits` field is zero; see [`StoryEngine::export_into`]).
    pub fn sinks(&self) -> &SinkModel {
        &self.sinks
    }

    /// Write the zones, transit histograms and sink counts into `file`, replacing what it held
    /// of them. Heights, unknown fields and the version are left alone. `exits` of every zone
    /// that has an exit count or a sink is filled from the transit model.
    pub fn export_into(&self, file: &mut LearnedFile) {
        file.zones = self.zones.export();
        file.transits = self.transit.stats();
        let mut sinks = self.sinks.counts();
        let exits = self.transit.exit_counts();
        let zones: BTreeSet<ZoneId> = sinks
            .keys()
            .copied()
            .chain(exits.iter().map(|(z, _)| *z))
            .collect();
        file.sinks = zones
            .into_iter()
            .map(|z| {
                let c: SinkCounts = sinks.remove(&z).unwrap_or_default();
                let n = exits.iter().find(|(e, _)| *e == z).map_or(0, |(_, n)| *n);
                (z, SinkCounts { exits: n, ..c })
            })
            .collect();
    }

    /// Replace the zones, routes and sink counts with those of `file`, as seen at `now`, and drop
    /// the open stories (they point at zones that no longer exist). Pauses, blind spots and
    /// appearance are not touched. Routes, exit counts and sinks that name a zone that was not
    /// restored (absent, invalid, a duplicate id or past the limits) are dropped.
    pub fn restore(&mut self, file: &LearnedFile, now: Instant) {
        let kept = self.zones.restore(&file.zones, now);
        let transits: Vec<TransitStats> = file
            .transits
            .iter()
            .filter(|s| kept.contains(&s.a) && kept.contains(&s.b))
            .cloned()
            .collect();
        let sinks = file.sinks.iter().filter(|(z, _)| kept.contains(z));
        let exits = sinks.clone().map(|(z, c)| (*z, c.exits));
        self.transit.restore(&transits, exits);
        self.sinks.restore(sinks.map(|(z, c)| (*z, *c)));
        self.open.clear();
    }

    /// Forget everything learned about `camera`: its zones, the routes and sinks that touch
    /// them, their blind spots and its open stories. Returns whether anything was dropped.
    pub fn forget_camera(&mut self, camera: &CameraKey) -> bool {
        let had = self.zones.forget_camera(camera);
        let gone = self.drop_forgotten();
        let before = self.open.len();
        self.open.retain(|o| o.from.camera != *camera);
        had || gone || self.open.len() != before
    }

    /// Forget everything learned and every open story; keep the paused cameras and the
    /// appearance settings.
    pub fn reset_learned(&mut self) {
        self.zones = ZoneLearner::new();
        self.transit = TransitModel::new();
        self.sinks.clear();
        self.blind.clear();
        self.open.clear();
        self.appearance.clear();
    }
}
