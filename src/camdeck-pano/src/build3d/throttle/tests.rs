use std::time::{Duration, Instant};

use super::*;

#[test]
fn progress_is_rate_limited() {
    let start = Instant::now();
    let mut throttle = ProgressThrottle::new(MIN_PROGRESS_INTERVAL);
    // 100 updates 10 ms apart: one second of work.
    let sent = (0..100)
        .filter(|i| throttle.admit(start + Duration::from_millis(i * 10)))
        .count();

    assert_eq!(sent, 2, "at most two lines a second");
    assert!(MIN_PROGRESS_INTERVAL >= Duration::from_millis(500));
    assert!(MIN_PROGRESS_INTERVAL <= Duration::from_secs(1));
}

#[test]
fn first_update_goes_through_at_once() {
    let mut throttle = ProgressThrottle::new(MIN_PROGRESS_INTERVAL);
    let now = Instant::now();

    assert!(throttle.admit(now));
    assert!(!throttle.admit(now));
    assert!(throttle.admit(now + MIN_PROGRESS_INTERVAL));
}

#[test]
fn eta_extrapolates_the_pace_so_far() {
    assert_eq!(eta_seconds(Duration::from_secs(30), 0.25), Some(90));
    assert_eq!(eta_seconds(Duration::from_secs(30), 1.0), Some(0));
}

#[test]
fn eta_is_unknown_at_the_start() {
    assert_eq!(eta_seconds(Duration::from_secs(5), 0.0), None);
    assert_eq!(eta_seconds(Duration::from_secs(5), 0.005), None);
    assert_eq!(eta_seconds(Duration::from_secs(5), f32::NAN), None);
}
