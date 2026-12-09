use time::macros::datetime;

use super::*;

#[test]
fn before_ten_it_is_today() {
    let now = datetime!(2026-12-10 06:30 +7);
    assert_eq!(next_daylight(now), datetime!(2026-12-10 10:00 +7));
}

#[test]
fn at_or_after_ten_it_is_tomorrow() {
    assert_eq!(
        next_daylight(datetime!(2026-12-10 10:00 +7)),
        datetime!(2026-12-11 10:00 +7)
    );
    assert_eq!(
        next_daylight(datetime!(2026-12-31 22:15 +7)),
        datetime!(2027-01-01 10:00 +7)
    );
}

#[test]
fn only_the_newest_wake_up_counts() {
    let mut r = Retry::default();
    let old = r.arm();
    let new = r.arm();
    assert!(!r.take(old));
    assert!(r.waiting);
    assert!(r.take(new));
    assert!(!r.waiting);
    assert!(!r.take(new), "a wake-up is used once");
}

#[test]
fn a_cancelled_wait_ignores_its_wake_up() {
    let mut r = Retry::default();
    let t = r.arm();
    r.waiting = false;
    assert!(!r.take(t));
}
