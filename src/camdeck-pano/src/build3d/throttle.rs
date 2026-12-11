//! Progress lines at most twice a second, with an estimate of the time left.

use std::time::{Duration, Instant};

/// The shortest gap between two progress lines (ADR-0073: 1-2 lines a second).
pub const MIN_PROGRESS_INTERVAL: Duration = Duration::from_millis(500);

/// Lets a progress update through only when [`MIN_PROGRESS_INTERVAL`] has passed since the
/// last one that went through. Time comes from the caller, so tests need no clock.
#[derive(Clone, Debug)]
pub struct ProgressThrottle {
    min_interval: Duration,
    last: Option<Instant>,
}

impl ProgressThrottle {
    /// A throttle with the given minimum gap.
    pub fn new(min_interval: Duration) -> Self {
        Self {
            min_interval,
            last: None,
        }
    }

    /// Whether an update at `now` may be sent; if so, it counts as sent.
    pub fn admit(&mut self, now: Instant) -> bool {
        let due = self
            .last
            .is_none_or(|last| now.saturating_duration_since(last) >= self.min_interval);
        if due {
            self.last = Some(now);
        }
        due
    }
}

/// Seconds left if the rest of the build goes as fast as the part done in `elapsed`. `None`
/// until 1 % is done, since an earlier estimate is noise.
pub fn eta_seconds(elapsed: Duration, fraction: f32) -> Option<u32> {
    const MIN_FRACTION: f32 = 0.01;
    if !(MIN_FRACTION..=1.0).contains(&fraction) {
        return None;
    }
    let left = elapsed.as_secs_f32() * (1.0 - fraction) / fraction;
    // `left` is finite and not negative here; `as` saturates the rare huge value.
    Some(left.round() as u32)
}

#[cfg(test)]
mod tests;
