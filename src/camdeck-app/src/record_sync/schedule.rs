//! When the next record round runs by itself (ADR-0063, "Pacing").
//!
//! The app ticks this every [`TICK_SECS`] seconds. After a good round the next one runs
//! [`EVERY_SECS`] later; a local edit brings it forward to [`SOON_SECS`], and an edit saved while
//! a round runs makes the round after it come [`SOON_SECS`] later. While offline the wait
//! doubles up to the backoff maximum and edits do not shorten it. After any other error nothing
//! runs by itself: the user has to act ("Try again", sign in, free space).

use camdeck_sync::records::pace::backoff_delay;

use crate::sync_flow::{SyncError, SyncReport};

/// Seconds between two ticks of the app's sync timer.
pub const TICK_SECS: u64 = 5;
/// Seconds from a good round to the next one.
pub const EVERY_SECS: u64 = 5 * 60;
/// Seconds from a local edit to the round that sends it.
pub const SOON_SECS: u64 = 10;

/// The automatic round timer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AutoSync {
    /// Ticks left before the next round; `None` when none is planned.
    wait: Option<u64>,
    /// Failed rounds in a row while offline.
    attempt: u32,
    /// An edit came while no round was planned (one was running); the next one runs soon.
    edited: bool,
}

fn ticks(secs: u64) -> u64 {
    secs.div_ceil(TICK_SECS).max(1)
}

/// A number in `[0, 1)` that differs per call, so devices of one account do not retry in step.
fn jitter() -> f64 {
    let bits = uuid::Uuid::new_v4().as_u128() >> 75;
    // 53 bits fit an f64 exactly.
    bits as f64 / (1u64 << 53) as f64
}

impl AutoSync {
    /// A round finished: plan the next one.
    pub fn finished(&mut self, result: &Result<SyncReport, SyncError>) {
        match result {
            Ok(_) => {
                self.attempt = 0;
                let secs = if self.edited { SOON_SECS } else { EVERY_SECS };
                self.edited = false;
                self.wait = Some(ticks(secs));
            }
            Err(SyncError::Network) => {
                let delay = backoff_delay(self.attempt, jitter());
                self.attempt = self.attempt.saturating_add(1);
                self.wait = Some(ticks(delay.as_secs()));
            }
            Err(_) => self.stop(),
        }
    }

    /// The synced config changed here: run soon, unless the app waits out an outage or an error.
    pub fn soon(&mut self) {
        if self.attempt != 0 {
            return;
        }
        match &mut self.wait {
            Some(w) => *w = (*w).min(ticks(SOON_SECS)),
            None => self.edited = true,
        }
    }

    /// One tick passed. True when a round is due now.
    pub fn tick(&mut self) -> bool {
        match &mut self.wait {
            Some(w) if *w <= 1 => {
                self.wait = None;
                true
            }
            Some(w) => {
                *w -= 1;
                false
            }
            None => false,
        }
    }

    /// Plan nothing (signed out, or an error the user has to fix).
    pub fn stop(&mut self) {
        *self = AutoSync::default();
    }

    /// Whether a round is planned.
    pub fn planned(&self) -> bool {
        self.wait.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_until_due(a: &mut AutoSync) -> u64 {
        let mut n = 0;
        while !a.tick() {
            n += 1;
            assert!(n < 10_000, "never due");
        }
        n + 1
    }

    #[test]
    fn a_good_round_plans_the_next_and_an_edit_brings_it_forward() {
        let mut a = AutoSync::default();
        assert!(!a.tick(), "nothing planned before the first round");
        a.finished(&Ok(SyncReport::default()));
        assert_eq!(run_until_due(&mut a), ticks(EVERY_SECS));
        assert!(!a.planned(), "due once");
        a.finished(&Ok(SyncReport::default()));
        a.soon();
        assert_eq!(run_until_due(&mut a), ticks(SOON_SECS));
    }

    #[test]
    fn an_edit_during_a_round_brings_the_next_one_forward() {
        let mut a = AutoSync::default();
        a.soon();
        assert!(!a.planned(), "an edit alone does not start sync");
        a.finished(&Ok(SyncReport::default()));
        assert_eq!(run_until_due(&mut a), ticks(SOON_SECS));
        a.finished(&Ok(SyncReport::default()));
        assert_eq!(run_until_due(&mut a), ticks(EVERY_SECS), "only once");
        a.soon();
        a.stop();
        a.finished(&Ok(SyncReport::default()));
        assert_eq!(
            run_until_due(&mut a),
            ticks(EVERY_SECS),
            "a sign-out drops it"
        );
    }

    #[test]
    fn offline_backs_off_and_ignores_edits() {
        let mut a = AutoSync::default();
        a.finished(&Err(SyncError::Network));
        let first = a.wait.expect("planned");
        a.soon();
        assert_eq!(a.wait, Some(first), "an edit does not cut the backoff");
        a.finished(&Err(SyncError::Network));
        let second = a.wait.expect("planned");
        assert!(second >= first, "the wait grows");
        a.finished(&Ok(SyncReport::default()));
        assert_eq!(a.attempt, 0);
    }

    #[test]
    fn other_errors_wait_for_the_user() {
        for e in [
            SyncError::BadCredentials,
            SyncError::StorageFull,
            SyncError::Refused,
            SyncError::Clock,
            SyncError::Disk,
            SyncError::Key,
        ] {
            let mut a = AutoSync::default();
            a.finished(&Ok(SyncReport::default()));
            a.finished(&Err(e));
            assert!(!a.planned(), "{e:?}");
        }
    }

    #[test]
    fn jitter_stays_in_range() {
        for _ in 0..100 {
            assert!((0.0..1.0).contains(&jitter()));
        }
    }
}
