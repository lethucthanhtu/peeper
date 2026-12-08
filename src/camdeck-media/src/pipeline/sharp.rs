//! When the CPU path may scale with Lanczos instead of bilinear (ADR-0053).
//!
//! Lanczos costs more per frame than bilinear. The governor watches the decode cost of each
//! access unit against the stream's frame interval and the queue-full drops; when the
//! decoder falls behind it drops back to bilinear for a cooldown.

use std::time::{Duration, Instant};

/// Share of the frame interval the decoder may spend per frame before Lanczos is dropped.
const BUDGET: f64 = 0.5;
/// How long bilinear stays on after the decoder fell behind.
pub(crate) const COOLDOWN: Duration = Duration::from_secs(5);
/// Weight of the newest sample in the moving average.
const ALPHA: f64 = 0.2;
/// Interval assumed until two timestamps arrived (25 fps).
const DEFAULT_INTERVAL_US: f64 = 40_000.0;

/// Decides per frame whether a requested Lanczos scale may run.
#[derive(Debug, Default)]
pub(crate) struct SharpGovernor {
    cost_us: Option<f64>,
    interval_us: Option<f64>,
    last_pts: Option<i64>,
    dropped: Option<u64>,
    off_until: Option<Instant>,
}

impl SharpGovernor {
    /// Whether Lanczos may run at `now`.
    pub(crate) fn allows(&self, now: Instant) -> bool {
        self.off_until.is_none_or(|t| now >= t)
    }

    /// One access unit took `cost` to decode and scale; `pts_us` is its stream time and
    /// `dropped` the pipeline's running count of queue-full drops.
    pub(crate) fn observe(
        &mut self,
        now: Instant,
        cost: Duration,
        pts_us: Option<i64>,
        dropped: u64,
    ) {
        if let (Some(pts), Some(last)) = (pts_us, self.last_pts) {
            let d = (pts - last) as f64;
            // Ignore jumps (reconnects, B-frame reorder) outside 5..=500 ms.
            if (5_000.0..=500_000.0).contains(&d) {
                self.interval_us = Some(ema(self.interval_us, d));
            }
        }
        if pts_us.is_some() {
            self.last_pts = pts_us;
        }
        let cost = ema(self.cost_us, cost.as_secs_f64() * 1e6);
        self.cost_us = Some(cost);
        let interval = self.interval_us.unwrap_or(DEFAULT_INTERVAL_US);
        let behind = cost > interval * BUDGET || self.dropped.is_some_and(|d| dropped > d);
        self.dropped = Some(dropped);
        if behind {
            if self.allows(now) {
                tracing::debug!(
                    cost_us = cost as u64,
                    interval_us = interval as u64,
                    "sharp scale off: decoder behind"
                );
            }
            self.off_until = Some(now + COOLDOWN);
            // Start the next window from the bilinear cost, not the Lanczos peak.
            self.cost_us = None;
        }
    }
}

fn ema(prev: Option<f64>, sample: f64) -> f64 {
    prev.map_or(sample, |p| p + ALPHA * (sample - p))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn cheap_frames_keep_lanczos_on() {
        let t0 = Instant::now();
        let mut g = SharpGovernor::default();
        for i in 0..50 {
            g.observe(t0 + MS * (i * 40), MS * 5, Some(i64::from(i) * 40_000), 0);
            assert!(g.allows(t0 + MS * (i * 40)));
        }
    }

    #[test]
    fn slow_frames_switch_to_bilinear_for_the_cooldown() {
        let t0 = Instant::now();
        let mut g = SharpGovernor::default();
        g.observe(t0, MS * 5, Some(0), 0);
        g.observe(t0 + MS * 40, MS * 5, Some(40_000), 0);
        // 30 ms per frame at 25 fps is over half the 40 ms interval.
        let mut at = t0 + MS * 80;
        for i in 0..20 {
            g.observe(at, MS * 30, Some(80_000 + i * 40_000), 0);
            if !g.allows(at) {
                break;
            }
            at += MS * 40;
        }
        assert!(!g.allows(at), "slow decode turned Lanczos off");
        assert!(!g.allows(at + COOLDOWN - MS));
        assert!(g.allows(at + COOLDOWN));
    }

    #[test]
    fn queue_drops_switch_to_bilinear() {
        let t0 = Instant::now();
        let mut g = SharpGovernor::default();
        g.observe(t0, MS, Some(0), 3);
        assert!(
            g.allows(t0),
            "the first count is the baseline... unless it rose"
        );
        g.observe(t0 + MS * 40, MS, Some(40_000), 4);
        assert!(!g.allows(t0 + MS * 41));
    }
}
