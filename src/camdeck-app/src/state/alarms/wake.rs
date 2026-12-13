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
    /// When the wake-up was noticed; events stamped before it are late.
    woke_at: SystemTime,
    /// When each camera's catch-up batch opened: on its first late event, however long after
    /// waking it comes, so a slow reconnect (an expired session) still gets its summary. A
    /// batch opens once per camera per wake and is never reopened.
    batches: HashMap<DeviceId, SystemTime>,
}

impl Wake {
    /// A wake-up with no catch-up batch opened yet.
    pub fn new(woke_at: SystemTime) -> Self {
        Self {
            woke_at,
            batches: HashMap::new(),
        }
    }

    /// Admits an event from `device` stamped `at` and arriving at `now` into the catch-up,
    /// opening the camera's batch on its first late event. True when the event happened
    /// before the wake-up and that batch is younger than [`HISTORY_WINDOW`]. An event that
    /// happens after waking is live and toasts as usual, and so is a late one after its
    /// camera's batch has closed: a camera clock running behind gets one summary, then its
    /// live toasts back.
    pub fn admit_late(&mut self, device: &DeviceId, at: SystemTime, now: SystemTime) -> bool {
        if at >= self.woke_at {
            return false;
        }
        let since = *self.batches.entry(device.clone()).or_insert(now);
        now.duration_since(since)
            .map_or(true, |age| age < HISTORY_WINDOW)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    const MIN: Duration = Duration::from_secs(60);
    const SEC: Duration = Duration::from_secs(1);

    fn at(secs: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000 + secs)
    }

    #[test]
    fn a_batch_closes_after_the_history_window() {
        let cam = DeviceId::bridge("ezviz", "a");
        let woke = at(3600);
        let mut wake = Wake::new(woke);
        assert!(wake.admit_late(&cam, at(10), woke));
        assert!(wake.admit_late(&cam, at(20), woke + HISTORY_WINDOW - SEC));
        assert!(!wake.admit_late(&cam, at(30), woke + HISTORY_WINDOW));
    }

    #[test]
    fn a_second_camera_opens_its_own_batch_after_the_first_closed() {
        let (a, b) = (
            DeviceId::bridge("ezviz", "a"),
            DeviceId::bridge("ezviz", "b"),
        );
        let woke = at(3600);
        let mut wake = Wake::new(woke);
        assert!(wake.admit_late(&a, at(10), woke));
        let later = woke + HISTORY_WINDOW + MIN;
        assert!(
            !wake.admit_late(&a, at(20), later),
            "camera A's batch has closed"
        );
        assert!(
            wake.admit_late(&b, at(20), later),
            "camera B's first late event opens B's"
        );
    }

    #[test]
    fn a_camera_reconnecting_hours_after_waking_still_gets_its_batch_once() {
        let cam = DeviceId::bridge("ezviz", "a");
        let woke = at(3600);
        let mut wake = Wake::new(woke);
        let first = woke + MIN * 180;
        assert!(wake.admit_late(&cam, at(10), first), "opens the batch");
        assert!(wake.admit_late(&cam, at(20), first + MIN));
        // A camera clock running behind: after its one batch, late-looking events toast.
        let closed = first + HISTORY_WINDOW;
        assert!(!wake.admit_late(&cam, woke - SEC, closed));
        assert!(
            !wake.admit_late(&cam, woke - SEC, closed + MIN * 60),
            "the batch never reopens in the same wake"
        );
    }

    #[test]
    fn an_event_at_the_wake_time_is_live() {
        let cam = DeviceId::bridge("ezviz", "a");
        let woke = at(3600);
        let mut wake = Wake::new(woke);
        assert!(!wake.admit_late(&cam, woke, woke));
        assert!(wake.admit_late(&cam, woke - SEC, woke));
    }
}
