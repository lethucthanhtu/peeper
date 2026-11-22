//! Owner: T2. Reconnect backoff with injected jitter.

use std::time::Duration;

/// Exponential backoff: `initial`, doubling per attempt, capped at `max`, then jittered by
/// up to `±jitter` (a fraction; 0.2 = ±20 %).
#[derive(Clone, Debug)]
pub struct Backoff {
    initial: Duration,
    max: Duration,
    jitter: f64,
    attempt: u32,
}

impl Backoff {
    pub fn new(initial: Duration, max: Duration, jitter: f64) -> Self {
        Self {
            initial,
            max,
            jitter: jitter.clamp(0.0, 1.0),
            attempt: 0,
        }
    }

    /// Delay before the next attempt. `unit_random` in `0.0..=1.0` maps linearly to
    /// `-jitter..=+jitter`; 0.5 means no jitter. Callers pass [`rand_unit`]; tests pass constants.
    pub fn next_delay(&mut self, unit_random: f64) -> Duration {
        let factor = 2u32.checked_pow(self.attempt).unwrap_or(u32::MAX);
        let base = self
            .initial
            .checked_mul(factor)
            .unwrap_or(self.max)
            .min(self.max);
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
