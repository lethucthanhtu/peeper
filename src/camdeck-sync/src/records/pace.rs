//! When to pull what, and how long to wait after a failure (ADR-0063).

use std::time::Duration;

use super::hlc::Hlc;
use super::state::SyncState;

/// First wait after a failed round.
pub const BACKOFF_START: Duration = Duration::from_secs(30);
/// Longest wait after failed rounds.
pub const BACKOFF_MAX: Duration = Duration::from_secs(15 * 60);
/// How far behind the c‍ursor an incremental pull starts, for writers whose clocks lag.
pub const PULL_OVERLAP_MS: u64 = 10 * 60 * 1000;
/// How often a full reconcile runs.
pub const FULL_EVERY_MS: u64 = 6 * 60 * 60 * 1000;

/// Wait before retry `attempt` (0 for the first retry): doubling from [`BACKOFF_START`] up to
/// [`BACKOFF_MAX`], then spread over its upper half by `jitter` in `[0, 1)`, so devices of one
/// account do not retry in step.
pub fn backoff_delay(attempt: u32, jitter: f64) -> Duration {
    let full = BACKOFF_START
        .saturating_mul(2u32.saturating_pow(attempt.min(16)))
        .min(BACKOFF_MAX);
    let half = full / 2;
    let jitter = if jitter.is_nan() {
        0.0
    } else {
        jitter.clamp(0.0, 1.0)
    };
    half + half.mul_f64(jitter)
}

/// Lower bound (exclusive, text order) for an incremental pull, or `None` to pull everything.
pub fn pull_floor(state: &SyncState) -> Option<String> {
    let cursor = Hlc::parse(state.cursor.as_deref()?).ok()?;
    Some(Hlc::floor(cursor.ms().saturating_sub(PULL_OVERLAP_MS)))
}

/// A full reconcile is due: on the first round of a session, and every [`FULL_EVERY_MS`].
pub fn needs_full(state: &SyncState, first_round: bool, now_ms: u64) -> bool {
    first_round
        || state
            .last_full_ms
            .is_none_or(|last| now_ms.saturating_sub(last) >= FULL_EVERY_MS)
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: &str = "00000000-0000-4000-8000-000000000001";

    #[test]
    fn backoff_doubles_with_jitter_and_caps() {
        assert_eq!(backoff_delay(0, 0.0), Duration::from_secs(15));
        assert_eq!(backoff_delay(0, 1.0), Duration::from_secs(30));
        assert_eq!(backoff_delay(1, 1.0), Duration::from_secs(60));
        assert_eq!(backoff_delay(5, 1.0), BACKOFF_MAX);
        assert_eq!(backoff_delay(u32::MAX, 0.999), backoff_delay(40, 0.999));
        assert!(backoff_delay(u32::MAX, 1.0) <= BACKOFF_MAX);
        assert!(backoff_delay(3, f64::NAN) >= backoff_delay(3, 0.0));
    }

    #[test]
    fn pull_floor_backs_off_the_cursor_by_the_overlap() {
        let mut state = SyncState::new(W.to_owned());
        assert_eq!(pull_floor(&state), None);
        state.cursor = Some(format!("{:013}-000003-{W}", PULL_OVERLAP_MS + 5));
        assert_eq!(pull_floor(&state), Some(Hlc::floor(5)));
        state.cursor = Some(format!("{:013}-000003-{W}", 5));
        assert_eq!(pull_floor(&state), Some(Hlc::floor(0)));
        state.cursor = Some("junk".to_owned());
        assert_eq!(pull_floor(&state), None);
    }

    #[test]
    fn full_reconcile_on_first_round_and_every_six_hours() {
        let mut state = SyncState::new(W.to_owned());
        assert!(needs_full(&state, false, 0));
        state.last_full_ms = Some(1_000);
        assert!(needs_full(&state, true, 1_000));
        assert!(!needs_full(&state, false, 1_000 + FULL_EVERY_MS - 1));
        assert!(needs_full(&state, false, 1_000 + FULL_EVERY_MS));
    }
}
