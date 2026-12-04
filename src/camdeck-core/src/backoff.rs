//! Owner: T2. Reconnect backoff with injected jitter.

use std::time::Duration;

/// The shared retry schedule for failed streams and bridges (ADR-0035): 2 s, 5 s, 15 s,
/// 30 s, then every 60 s for as long as the caller keeps retrying.
pub const RETRY_STEPS: [Duration; 5] = [
    Duration::from_secs(2),
    Duration::from_secs(5),
    Duration::from_secs(15),
    Duration::from_secs(30),
    Duration::from_secs(60),
];

/// Jitter of [`Backoff::retry`]: ±20 %, so tiles that failed together do not retry together.
pub const RETRY_JITTER: f64 = 0.2;

#[derive(Clone, Debug)]
enum Schedule {
    /// `initial`, doubling per attempt, capped at `max`.
    Doubling { initial: Duration, max: Duration },
    /// Fixed steps; the last one repeats.
    Steps(&'static [Duration]),
}

/// Reconnect backoff, jittered by up to `±jitter` (a fraction; 0.2 = ±20 %). Either doubles
/// from `initial` up to `max` ([`Backoff::new`]) or walks fixed steps ([`Backoff::stepped`]).
#[derive(Clone, Debug)]
pub struct Backoff {
    schedule: Schedule,
    jitter: f64,
    attempt: u32,
}

impl Backoff {
    pub fn new(initial: Duration, max: Duration, jitter: f64) -> Self {
        Self {
            schedule: Schedule::Doubling { initial, max },
            jitter: jitter.clamp(0.0, 1.0),
            attempt: 0,
        }
    }

    /// Walks `steps` one per attempt and repeats the last step forever. An empty list means
    /// no delay.
    pub fn stepped(steps: &'static [Duration], jitter: f64) -> Self {
        Self {
            schedule: Schedule::Steps(steps),
            jitter: jitter.clamp(0.0, 1.0),
            attempt: 0,
        }
    }

    /// The shared retry schedule: [`RETRY_STEPS`] with [`RETRY_JITTER`].
    pub fn retry() -> Self {
        Self::stepped(&RETRY_STEPS, RETRY_JITTER)
    }

    /// Delay before the next attempt. `unit_random` in `0.0..=1.0` maps linearly to
    /// `-jitter..=+jitter`; 0.5 means no jitter. Callers pass [`rand_unit`]; tests pass constants.
    pub fn next_delay(&mut self, unit_random: f64) -> Duration {
        let base = match &self.schedule {
            Schedule::Doubling { initial, max } => {
                let factor = 2u32.checked_pow(self.attempt).unwrap_or(u32::MAX);
                initial.checked_mul(factor).unwrap_or(*max).min(*max)
            }
            Schedule::Steps(steps) => {
                let i = (self.attempt as usize).min(steps.len().saturating_sub(1));
                steps.get(i).copied().unwrap_or_default()
            }
        };
        self.attempt = self.attempt.saturating_add(1);
        let offset = self.jitter * (unit_random.clamp(0.0, 1.0) * 2.0 - 1.0);
        let nanos = (base.as_nanos() as f64 * (1.0 + offset)).round();
        Duration::from_nanos(nanos as u64)
    }

    pub fn reset(&mut self) {
        self.attempt = 0;
    }

    /// Number of delays handed out since the last reset.
    pub fn attempt(&self) -> u32 {
        self.attempt
    }
}

/// Uniform random number in `0.0..1.0`; the only randomness backoff callers inject.
pub fn rand_unit() -> f64 {
    fastrand::f64()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_doubles_caps_and_jitters() {
        let mut b = Backoff::new(Duration::from_secs(1), Duration::from_secs(30), 0.2);
        let d: Vec<_> = (0..7).map(|_| b.next_delay(0.5).as_secs()).collect();
        assert_eq!(d, [1, 2, 4, 8, 16, 30, 30]); // 0.5 = no jitter
        b.reset();
        assert_eq!(b.next_delay(1.0), Duration::from_millis(1200));
        assert_eq!(
            Backoff::new(Duration::from_secs(1), Duration::from_secs(30), 0.2).next_delay(0.0),
            Duration::from_millis(800)
        );
    }

    #[test]
    fn retry_schedule_steps_then_repeats_the_last_step() {
        let mut b = Backoff::retry();
        let d: Vec<_> = (0..8).map(|_| b.next_delay(0.5).as_secs()).collect();
        assert_eq!(d, [2, 5, 15, 30, 60, 60, 60, 60]);
        assert_eq!(b.attempt(), 8);
        assert_eq!(b.next_delay(1.0), Duration::from_secs(72));
        assert_eq!(b.next_delay(0.0), Duration::from_secs(48));
        b.reset();
        assert_eq!(b.next_delay(0.5), Duration::from_secs(2));
        assert_eq!(Backoff::stepped(&[], 0.2).next_delay(1.0), Duration::ZERO);
    }

    #[test]
    fn attempt_counts_and_never_overflows() {
        let mut b = Backoff::new(Duration::from_secs(1), Duration::from_secs(30), 0.0);
        for _ in 0..100 {
            assert!(b.next_delay(0.5) <= Duration::from_secs(30));
        }
        assert_eq!(b.attempt(), 100);
        b.reset();
        assert_eq!(b.attempt(), 0);
        assert!((0.0..1.0).contains(&rand_unit()));
    }
}
