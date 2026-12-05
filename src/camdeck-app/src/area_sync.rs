//! Pure pacing for pushing a preset's detection area to the camera itself (ADR-0027, P3).
//!
//! After a preset move the app may write the preset's saved area into the camera's own
//! detection area. The camera's cloud is slow and rate limited, so pushes are paced: one push
//! in flight per camera, and at most one push per [`COOLDOWN`]. A push that is not allowed yet
//! is retried later rather than dropped, so the camera ends up with the area of the preset it
//! looks at last.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use camdeck_core::ids::DeviceId;

/// How long a camera stays on a preset before its area is pushed: quick preset hopping
/// pushes only for the preset it stops at.
pub const SETTLE: Duration = Duration::from_millis(1500);
/// The shortest time between two pushes to one camera.
pub const COOLDOWN: Duration = Duration::from_secs(30);
/// The notification kind of a failed push.
pub const EVENT_KIND: &str = "preset_area_sync";

/// What to do with a push that is due.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Due {
    /// Try again after this long.
    Wait(Duration),
    /// Push now; the reply carries this tag.
    Push(u64),
}

#[derive(Debug, Default, Clone)]
pub struct AreaSync {
    seq: u64,
    in_flight: HashMap<DeviceId, u64>,
    last_push: HashMap<DeviceId, Instant>,
}

impl AreaSync {
    /// Decides whether a push to `id` may start at `now`, and records it when it may.
    pub fn due(&mut self, id: &DeviceId, now: Instant) -> Due {
        if self.in_flight.contains_key(id) {
            return Due::Wait(SETTLE);
        }
        if let Some(last) = self.last_push.get(id) {
            let since = now.saturating_duration_since(*last);
            if since < COOLDOWN {
                return Due::Wait(COOLDOWN - since);
            }
        }
        self.seq += 1;
        self.in_flight.insert(id.clone(), self.seq);
        self.last_push.insert(id.clone(), now);
        Due::Push(self.seq)
    }

    /// Ends push `seq` to `id`. False for a reply that is not the push in flight.
    pub fn done(&mut self, id: &DeviceId, seq: u64) -> bool {
        if self.in_flight.get(id) == Some(&seq) {
            self.in_flight.remove(id);
            true
        } else {
            false
        }
    }

    /// Drops everything about a removed camera.
    pub fn forget(&mut self, id: &DeviceId) {
        self.in_flight.remove(id);
        self.last_push.remove(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id() -> DeviceId {
        DeviceId::new("bridge:ezviz:fake")
    }

    #[test]
    fn first_push_goes_and_a_second_waits_while_in_flight() {
        let mut s = AreaSync::default();
        let t = Instant::now();
        let Due::Push(seq) = s.due(&id(), t) else {
            panic!("first push must go");
        };
        assert_eq!(s.due(&id(), t), Due::Wait(SETTLE));
        assert!(s.done(&id(), seq));
        assert!(!s.done(&id(), seq), "a reply ends a push once");
    }

    #[test]
    fn cooldown_waits_for_the_rest_of_the_window() {
        let mut s = AreaSync::default();
        let t = Instant::now();
        let Due::Push(seq) = s.due(&id(), t) else {
            panic!("first push must go");
        };
        s.done(&id(), seq);
        assert_eq!(
            s.due(&id(), t + Duration::from_secs(10)),
            Due::Wait(Duration::from_secs(20))
        );
        assert!(matches!(s.due(&id(), t + COOLDOWN), Due::Push(_)));
    }

    #[test]
    fn a_stale_reply_is_ignored_and_forget_clears() {
        let mut s = AreaSync::default();
        let t = Instant::now();
        let Due::Push(seq) = s.due(&id(), t) else {
            panic!("first push must go");
        };
        assert!(!s.done(&id(), seq + 1));
        s.forget(&id());
        assert!(matches!(s.due(&id(), t), Due::Push(_)));
    }
}
