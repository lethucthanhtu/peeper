//! Catch-up after the PC wakes from sleep (ADR-0076).
//!
//! While the PC sleeps, Peeper is suspended. On wake the bridges reconnect and deliver the
//! events from the sleep, each stamped with its own (past) time. Those are not old by the
//! start-up rule (they happened after Peeper started), so without this they would each toast.
//! A wake-up arms a catch-up instead: like the start-up history, a camera's first event from
//! before the wake opens that camera's batch, and late events inside it count into one summary.

use std::collections::HashMap;
use std::time::SystemTime;

use camdeck_core::ids::DeviceId;

use super::HISTORY_WINDOW;

/// The last wake-up from sleep, as seen by the composition layer's wall-clock watch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wake {
    /// The last time Peeper was seen running before the sleep; plays the role of the
    /// start-up seen marker.
    pub asleep_since: SystemTime,
    /// When the wake-up was noticed; events stamped before it are late.
    pub woke_at: SystemTime,
    /// When each camera's catch-up batch opened: on its first late event, so a slow
    /// reconnect (an expired session, a captcha) still gets its summary.
    batches: HashMap<DeviceId, SystemTime>,
}

impl Wake {
    /// A wake-up with no catch-up batch opened yet.
    pub fn new(asleep_since: SystemTime, woke_at: SystemTime) -> Self {
        Self {
            asleep_since,
            woke_at,
            batches: HashMap::new(),
        }
    }

    /// Whether an event from `device` stamped `at` and arriving at `now` is part of the
    /// catch-up: it happened before the wake-up and its camera's batch, opened by the first
    /// such event, is younger than [`HISTORY_WINDOW`]. An event that happens after waking is
    /// live and toasts as usual.
    pub fn catch_up(&mut self, device: &DeviceId, at: SystemTime, now: SystemTime) -> bool {
        if at >= self.woke_at {
            return false;
        }
        let since = *self.batches.entry(device.clone()).or_insert(now);
        now.duration_since(since)
            .map_or(true, |age| age < HISTORY_WINDOW)
    }

    /// Whether an event stamped `at` happened during the sleep, so it would have toasted.
    /// One from before the sleep is a replay of something Peeper already handled.
    pub fn missed(&self, at: SystemTime) -> bool {
        at > self.asleep_since
    }
}
