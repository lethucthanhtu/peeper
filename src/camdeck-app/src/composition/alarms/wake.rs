//! Notices that the PC woke from sleep, so late alarms become one summary (ADR-0076).
//!
//! A timer ticks every [`TICK`] and compares the wall clock with the previous tick. While the
//! PC sleeps (S3, hibernate, Modern Standby) the process does not run, so the first tick after
//! waking sees a gap far longer than the period. That works whether or not the monotonic clock
//! counts the sleep, needs no OS hook, and the reducer stays free of OS calls: it only gets
//! [`Msg::WokeFromSleep`]. Normal ticks send nothing, so an idle window is not repainted.

use std::time::{Duration, SystemTime};

use crate::composition::Runtime;
use crate::composition::runtime::Notifier;
use crate::state::Msg;

/// How often the wall clock is checked.
const TICK: Duration = Duration::from_secs(2);

/// A wall-clock gap between two ticks longer than this means the PC slept. Far above
/// [`TICK`], so a busy runtime does not look like a sleep; far below any real sleep.
const SLEEP_GAP: Duration = Duration::from_secs(30);

/// The wall-clock watch, free of timers so it can be tested with synthetic times.
#[derive(Debug)]
struct WakeWatch {
    last: SystemTime,
}

impl WakeWatch {
    fn new(now: SystemTime) -> Self {
        Self { last: now }
    }

    /// Records a tick at `now`. Returns the last time seen awake when the gap since the
    /// previous tick is a sleep. A clock set back only moves the reference.
    fn tick(&mut self, now: SystemTime) -> Option<SystemTime> {
        let last = std::mem::replace(&mut self.last, now);
        now.duration_since(last)
            .is_ok_and(|gap| gap > SLEEP_GAP)
            .then_some(last)
    }
}

async fn run_wake_watch(notifier: Notifier) {
    let mut interval = tokio::time::interval(TICK);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut watch = WakeWatch::new(SystemTime::now());
    loop {
        interval.tick().await;
        let now = SystemTime::now();
        if let Some(asleep_since) = watch.tick(now) {
            let slept = now.duration_since(asleep_since).unwrap_or_default();
            tracing::info!(slept_secs = slept.as_secs(), "woke from sleep");
            notifier.send(Msg::WokeFromSleep { woke_at: now });
        }
    }
}

impl Runtime {
    /// Starts the sleep watch. Call once: it runs for the life of the runtime.
    pub fn start_wake_watch(&self) {
        self.handle.spawn(run_wake_watch(self.notifier()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(secs: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000 + secs)
    }

    #[test]
    fn normal_ticks_send_nothing() {
        let mut watch = WakeWatch::new(at(0));
        for s in (2..=120).step_by(2) {
            assert_eq!(watch.tick(at(s)), None);
        }
        // A slow tick on a busy machine is not a sleep.
        assert_eq!(watch.tick(at(120 + 20)), None);
    }

    #[test]
    fn a_gap_above_the_threshold_emits_once() {
        let mut watch = WakeWatch::new(at(0));
        assert_eq!(watch.tick(at(2)), None);
        assert_eq!(watch.tick(at(2 + 3600)), Some(at(2)));
        assert_eq!(
            watch.tick(at(4 + 3600)),
            None,
            "only the first tick after waking"
        );
    }

    #[test]
    fn the_gap_must_exceed_the_threshold() {
        let mut watch = WakeWatch::new(at(0));
        assert_eq!(watch.tick(at(30)), None, "exactly 30 s is not a sleep");
        assert_eq!(watch.tick(at(30 + 31)), Some(at(30)));
    }

    #[test]
    fn a_clock_set_back_is_not_a_sleep() {
        let mut watch = WakeWatch::new(at(1000));
        assert_eq!(watch.tick(at(10)), None);
        assert_eq!(watch.tick(at(12)), None, "the new time is the reference");
    }
}
