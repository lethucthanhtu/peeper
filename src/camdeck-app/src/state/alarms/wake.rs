//! Catch-up after the PC wakes from sleep (ADR-0076).
//!
//! While the PC sleeps, Peeper is suspended. On wake the bridges reconnect and deliver the
//! events from the sleep, each stamped with its own (past) time. Those are not old by the
//! start-up rule (they happened after Peeper started), so without this they would each toast.
//! A wake-up opens a catch-up window instead: events from the sleep that arrive inside it
//! count into one summary, as the start-up history does.

use std::time::SystemTime;

use super::HISTORY_WINDOW;

/// The last wake-up from sleep, as seen by the composition layer's wall-clock watch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Wake {
    /// The last time Peeper was seen running before the sleep; plays the role of the
    /// start-up seen marker.
    pub asleep_since: SystemTime,
    /// When the wake-up was noticed; the catch-up window opens here.
    pub woke_at: SystemTime,
}

impl Wake {
    /// Whether an event stamped `at` and arriving at `now` is part of the catch-up: the
    /// window ([`HISTORY_WINDOW`] after waking) is still open and the event happened before
    /// the wake-up. An event that happens after waking is live and toasts as usual.
    pub fn catch_up(&self, at: SystemTime, now: SystemTime) -> bool {
        let open = now
            .duration_since(self.woke_at)
            .map_or(true, |age| age < HISTORY_WINDOW);
        open && at < self.woke_at
    }

    /// Whether an event stamped `at` happened during the sleep, so it would have toasted.
    /// One from before the sleep is a replay of something Peeper already handled.
    pub fn missed(&self, at: SystemTime) -> bool {
        at > self.asleep_since
    }
}
