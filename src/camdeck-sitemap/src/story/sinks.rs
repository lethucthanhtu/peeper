//! Sorting the people who were not seen again into the four sinks.

use super::{Open, StoryEngine};
use crate::sinks::Sink;
use crate::tracker::TrackEvent;
use crate::zones::ZoneId;

impl StoryEngine {
    /// Where a track that ended at `ev` and left through `exit` goes if it is not seen again.
    pub(super) fn classify(&self, exit: ZoneId, ev: &TrackEvent) -> Sink {
        let (at, speed) = match ev {
            TrackEvent::Ended { at, speed, .. } => (*at, *speed),
            TrackEvent::Started { at, .. } => (*at, 0.0),
        };
        let blind = self.blind.get(&exit).is_some_and(|v| !v.is_empty());
        Sink::classify(at, speed, blind)
    }

    /// The retention time of `o` passed: when nobody linked it, count its sink. A zone that was
    /// forgotten in the meantime counts nothing.
    pub(super) fn settle(&mut self, o: &Open) {
        if o.arrived.is_none() && self.zones.view_of(o.exit).is_some() {
            self.sinks.add(o.exit, o.sink);
        }
    }
}
