//! Shared test helpers for crates that enable `camdeck-core/test-support`.

use std::time::{Duration, Instant};

/// Polls `cond` every `step` until it returns `true` or `timeout` elapses.
pub fn poll_until(timeout: Duration, step: Duration, mut cond: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if cond() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(step);
    }
}

/// Polls `cond` every `step` until it returns `true`, panicking with `what` if `timeout` elapses.
pub fn wait_until(what: &str, timeout: Duration, step: Duration, cond: impl FnMut() -> bool) {
    assert!(
        poll_until(timeout, step, cond),
        "timed out after {timeout:?}: {what}"
    );
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    #[test]
    fn poll_until_returns_immediately_when_true() {
        assert!(poll_until(Duration::ZERO, Duration::from_millis(1), || {
            true
        }));
    }

    #[test]
    fn poll_until_waits_until_condition_becomes_true() {
        let tries = AtomicUsize::new(0);
        let ok = poll_until(Duration::from_secs(1), Duration::from_millis(1), || {
            tries.fetch_add(1, Ordering::Relaxed) >= 2
        });
        assert!(ok);
        assert!(tries.load(Ordering::Relaxed) >= 3);
    }

    #[test]
    fn poll_until_returns_false_on_timeout() {
        assert!(!poll_until(
            Duration::from_millis(5),
            Duration::from_millis(2),
            || false
        ));
    }
}
