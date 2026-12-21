//! Age-based cleanup shared by every timestamped entry point of [`StoryEngine`], so retention
//! holds even when `tick` is not called.

use std::time::Instant;

use super::{ARRIVED_LINGER, StoryEngine};
use crate::RETENTION;

impl StoryEngine {
    /// Wipes appearance older than [`RETENTION`], drops stories that arrived more than
    /// [`ARRIVED_LINGER`] ago and forgets views that stopped reporting, together with their
    /// routes and blind spots.
    pub(super) fn expire(&mut self, t: Instant) {
        self.appearance.wipe_older_than(t, RETENTION);
        self.open.retain(|o| {
            o.arrived
                .as_ref()
                .is_none_or(|(at, _)| t.saturating_duration_since(*at) <= ARRIVED_LINGER)
        });
        self.zones.evict_stale(t);
        self.drop_forgotten();
    }

    /// Drop the routes, sink counts and blind spots of every zone the learner forgot. Returns
    /// whether there was any.
    pub(super) fn drop_forgotten(&mut self) -> bool {
        let gone = self.zones.take_forgotten();
        if gone.is_empty() {
            return false;
        }
        self.transit.forget(&gone);
        self.sinks.forget(&gone);
        self.blind.retain(|z, _| !gone.contains(z));
        true
    }
}
