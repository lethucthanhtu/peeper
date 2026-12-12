//! Catch-up after the PC wakes from sleep (ADR-0076).
//!
//! While the PC sleeps, Peeper is suspended. On wake the bridges reconnect and deliver the
//! events from the sleep, each stamped with its own (past) time. Those are not old by the
//! start-up rule (they happened after Peeper started), so without this they would each toast.
//! A wake-up arms a catch-up instead: like the start-up history, a camera's first event from
//! before the wake opens that camera's batch, and late events inside it count into one summary.

use std::collections::HashMap;
use std::time::{Duration, SystemTime};

use camdeck_core::ids::DeviceId;

use super::HISTORY_WINDOW;

/// How long after waking a camera's first late event may still open its catch-up batch.
/// Covers the network coming back and a bridge logging in again with retries. It also bounds
/// the harm of a camera clock running behind, whose live events look late: after this, a
/// camera with no batch gets none, and its late events toast as before the change.
pub const CATCH_UP_START: Duration = Duration::from_secs(5 * 60);

/// The last wake-up from sleep, as seen by the composition layer's wall-clock watch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wake {
    /// When the wake-up was noticed; events stamped before it are late.
    pub woke_at: SystemTime,
    /// When each camera's catch-up batch opened: on its first late event, so a slow
    /// reconnect (an expired session) still gets its summary.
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
    /// happens after waking is live and toasts as usual, and so is a camera's first late
    /// event that arrives more than [`CATCH_UP_START`] after waking.
    pub fn admit_late(&mut self, device: &DeviceId, at: SystemTime, now: SystemTime) -> bool {
        if at >= self.woke_at {
            return false;
        }
        let since = match self.batches.get(device) {
            Some(since) => *since,
            None => {
                let too_late = now
                    .duration_since(self.woke_at)
                    .is_ok_and(|after| after > CATCH_UP_START);
                if too_late {
                    return false;
                }
                self.batches.insert(device.clone(), now);
                now
            }
        };
        now.duration_since(since)
            .map_or(true, |age| age < HISTORY_WINDOW)
    }
}

#[cfg(test)]
mod tests {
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
    fn a_first_late_event_after_the_start_bound_opens_no_batch() {
        let cam = DeviceId::bridge("ezviz", "a");
        let woke = at(3600);
        let mut wake = Wake::new(woke);
        assert!(wake.admit_late(&cam, at(10), woke + CATCH_UP_START));
        let mut wake = Wake::new(woke);
        assert!(!wake.admit_late(&cam, at(10), woke + CATCH_UP_START + SEC));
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
