//! Pure pacing for pushing a preset's detection area to the camera itself (ADR-0027, P3).
//!
//! After a preset move the app may write the preset's saved area into the camera's own
//! detection area. The push goes as soon as the camera is known to rest on the preset: at once
//! when the position observer confirmed the arrival, after [`SETTLE`] when nothing can confirm
//! it. The camera's cloud is slow and rate limited, so pushes are still paced, but only where
//! that costs nothing: one push in flight per camera, the area the camera already got is not
//! sent again within [`COOLDOWN`], and a camera flapping between presets gets at most
//! [`BURST`] pushes per [`COOLDOWN`]. A push that is not allowed yet is retried later rather
//! than dropped, so the camera ends up with the area of the preset it looks at last. A failed
//! push is retried a few times with a growing wait ([`RETRY`]).

use std::collections::HashMap;
use std::time::{Duration, Instant};

use camdeck_core::area::DetectionArea;
use camdeck_core::ids::DeviceId;

/// How long a camera stays on a preset before its area is pushed, when no observer confirms
/// the arrival: quick preset hopping pushes only for the preset it stops at.
pub const SETTLE: Duration = Duration::from_millis(1500);
/// How long the area a camera already got is not pushed again, and the window of [`BURST`].
pub const COOLDOWN: Duration = Duration::from_secs(30);
/// The most pushes to one camera within one [`COOLDOWN`]; more mean it flaps between presets.
pub const BURST: usize = 3;
/// The waits before retrying a failed push, one per retry; after the last the push is given up
/// until the camera moves or the area changes.
pub const RETRY: [Duration; 3] = [
    Duration::from_secs(1),
    Duration::from_secs(3),
    Duration::from_secs(10),
];
/// The notification kind of a failed push.
pub const EVENT_KIND: &str = "preset_area_sync";

/// What to do with a push that is due.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Due {
    /// Try again after this long.
    Wait(Duration),
    /// Push now; the reply carries this tag.
    Push(u64),
    /// The camera already got this area within [`COOLDOWN`]: nothing to do.
    Skip,
}

/// How long after a move to wait before a push is due. `arrived`: the observer saw the camera
/// rest on its preset. `travelling`: an own trip the observer will confirm is on its way; its
/// arrival schedules the real push, so this one is only the fallback for an arrival never seen.
#[must_use]
pub fn delay(arrived: bool, travelling: bool) -> Duration {
    if arrived {
        Duration::ZERO
    } else if travelling {
        crate::state::OWN_MOVE_WINDOW
    } else {
        SETTLE
    }
}

/// The pushes to one camera.
#[derive(Debug, Default, Clone)]
struct Camera {
    /// The tag of the push in flight, if one is.
    in_flight: Option<u64>,
    /// The area of the latest push, unless it failed.
    area: Option<DetectionArea>,
    /// When the latest pushes started, oldest first, at most [`BURST`].
    starts: Vec<Instant>,
    /// The move count the failed pushes belong to, and how many retries it has had.
    failed: Option<(u64, usize)>,
}

#[derive(Debug, Default, Clone)]
pub struct AreaSync {
    seq: u64,
    cameras: HashMap<DeviceId, Camera>,
}

impl AreaSync {
    /// Decides whether `area` may be pushed to `id` at `now`, and records it when it may.
    pub fn due(&mut self, id: &DeviceId, area: &DetectionArea, now: Instant) -> Due {
        let cam = self.cameras.entry(id.clone()).or_default();
        if cam.in_flight.is_some() {
            return Due::Wait(SETTLE);
        }
        let last = cam.starts.last().copied();
        let within = |at: Instant| now.saturating_duration_since(at) < COOLDOWN;
        if cam.area.as_ref() == Some(area) && last.is_some_and(within) {
            return Due::Skip;
        }
        if cam.starts.len() >= BURST
            && let Some(oldest) = cam.starts.first().copied().filter(|at| within(*at))
        {
            return Due::Wait(COOLDOWN - now.saturating_duration_since(oldest));
        }
        if cam.starts.len() >= BURST {
            cam.starts.remove(0);
        }
        self.seq += 1;
        cam.in_flight = Some(self.seq);
        cam.area = Some(area.clone());
        cam.starts.push(now);
        Due::Push(self.seq)
    }

    /// Ends push `seq` to `id`, which the camera took when `ok`. False for a reply that is not
    /// the push in flight. A failed push lets the same area go again.
    pub fn done(&mut self, id: &DeviceId, seq: u64, ok: bool) -> bool {
        let Some(cam) = self
            .cameras
            .get_mut(id)
            .filter(|c| c.in_flight == Some(seq))
        else {
            return false;
        };
        cam.in_flight = None;
        if ok {
            cam.failed = None;
        } else {
            cam.area = None;
        }
        true
    }

    /// After a failed push to `id` during move `moves`: how long to wait before the next try, or
    /// `None` once [`RETRY`] is used up. A new move starts a fresh series of retries.
    pub fn retry(&mut self, id: &DeviceId, moves: u64) -> Option<Duration> {
        let cam = self.cameras.get_mut(id)?;
        let tries = match cam.failed {
            Some((m, tries)) if m == moves => tries,
            _ => 0,
        };
        cam.failed = Some((moves, tries + 1));
        RETRY.get(tries).copied()
    }

    /// Drops everything about a removed camera.
    pub fn forget(&mut self, id: &DeviceId) {
        self.cameras.remove(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use camdeck_core::area::DetectionZone;

    fn id() -> DeviceId {
        DeviceId::new("bridge:ezviz:fake")
    }

    /// An area with only cell (`x`, 0) on, so each `x` is a different area.
    fn area(x: u8) -> DetectionArea {
        let mut a = DetectionArea::new(DetectionZone::Motion, 4, 4).expect("a 4x4 grid");
        a.fill(false);
        a.set(x, 0, true);
        a
    }

    fn push(s: &mut AreaSync, a: &DetectionArea, at: Instant) -> u64 {
        match s.due(&id(), a, at) {
            Due::Push(seq) => seq,
            other => panic!("expected a push, got {other:?}"),
        }
    }

    #[test]
    fn first_push_goes_and_a_second_waits_while_in_flight() {
        let mut s = AreaSync::default();
        let t = Instant::now();
        let seq = push(&mut s, &area(0), t);
        assert_eq!(s.due(&id(), &area(1), t), Due::Wait(SETTLE));
        assert!(s.done(&id(), seq, true));
        assert!(!s.done(&id(), seq, true), "a reply ends a push once");
    }

    /// QC review 1, item 3: the cooldown holds back only the area the camera already has.
    #[test]
    fn a_new_area_goes_at_once_and_only_a_repeat_waits_for_the_cooldown() {
        let mut s = AreaSync::default();
        let t = Instant::now();
        let seq = push(&mut s, &area(0), t);
        s.done(&id(), seq, true);
        let one_s = Duration::from_secs(1);
        let seq = push(&mut s, &area(1), t + one_s);
        s.done(&id(), seq, true);
        assert_eq!(s.due(&id(), &area(1), t + 2 * one_s), Due::Skip);
        push(&mut s, &area(1), t + one_s + COOLDOWN);
    }

    #[test]
    fn a_failed_push_lets_the_same_area_go_again() {
        let mut s = AreaSync::default();
        let t = Instant::now();
        let seq = push(&mut s, &area(0), t);
        assert!(s.done(&id(), seq, false));
        push(&mut s, &area(0), t + Duration::from_secs(1));
    }

    /// A camera flapping between presets gets [`BURST`] pushes per [`COOLDOWN`], then waits
    /// for the oldest to leave the window.
    #[test]
    fn flapping_between_presets_is_paced() {
        let mut s = AreaSync::default();
        let t = Instant::now();
        let one_s = Duration::from_secs(1);
        for i in 0..BURST {
            let n = u32::try_from(i).unwrap();
            let seq = push(&mut s, &area(u8::try_from(i % 2).unwrap()), t + one_s * n);
            s.done(&id(), seq, true);
        }
        let later = t + 10 * one_s;
        assert_eq!(
            s.due(&id(), &area(1), later),
            Due::Wait(COOLDOWN - 10 * one_s)
        );
        push(&mut s, &area(1), t + COOLDOWN);
    }

    #[test]
    fn a_stale_reply_is_ignored_and_forget_clears() {
        let mut s = AreaSync::default();
        let t = Instant::now();
        let seq = push(&mut s, &area(0), t);
        assert!(!s.done(&id(), seq + 1, true));
        s.forget(&id());
        push(&mut s, &area(0), t);
    }

    #[test]
    fn retries_back_off_per_move_and_a_success_resets_them() {
        let mut s = AreaSync::default();
        let t = Instant::now();
        let seq = push(&mut s, &area(0), t);
        s.done(&id(), seq, false);
        assert_eq!(s.retry(&id(), 1), Some(RETRY[0]));
        assert_eq!(s.retry(&id(), 1), Some(RETRY[1]));
        assert_eq!(s.retry(&id(), 1), Some(RETRY[2]));
        assert_eq!(s.retry(&id(), 1), None, "bounded");
        assert_eq!(s.retry(&id(), 2), Some(RETRY[0]), "a new move starts over");
        let seq = push(&mut s, &area(0), t);
        s.done(&id(), seq, true);
        assert_eq!(s.retry(&id(), 2), Some(RETRY[0]), "a success resets");
        assert_eq!(s.retry(&DeviceId::new("other"), 1), None, "unknown camera");
    }

    #[test]
    fn the_delay_follows_what_the_observer_knows() {
        assert_eq!(delay(true, false), Duration::ZERO);
        assert_eq!(delay(false, true), crate::state::OWN_MOVE_WINDOW);
        assert_eq!(delay(false, false), SETTLE);
    }
}
