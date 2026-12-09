//! The wait behind "Try again in daylight", on a scripted clock.

use time::OffsetDateTime;
use time::macros::datetime;

use super::*;
use crate::preset_schedule::Clock;

/// Reads out the scripted times one by one, then keeps the last one.
struct Script(Mutex<VecDeque<Option<OffsetDateTime>>>);

impl Script {
    fn new(times: &[Option<OffsetDateTime>]) -> Arc<Self> {
        Arc::new(Self(Mutex::new(times.iter().copied().collect())))
    }

    fn reads_left(&self) -> usize {
        lock(&self.0).len()
    }
}

impl Clock for Script {
    fn now_local(&self) -> Option<OffsetDateTime> {
        let mut q = lock(&self.0);
        if q.len() > 1 {
            q.pop_front().flatten()
        } else {
            q.front().copied().flatten()
        }
    }
}

fn waiting_runner(clock: Arc<Script>) -> Runner {
    let (mut r, _) = runner(FakeSource::default(), FakeSite::default());
    r.clock = clock;
    r
}

#[tokio::test]
async fn the_wait_ends_at_ten_in_the_morning() {
    let clock = Script::new(&[
        Some(datetime!(2026-12-10 21:00 +7)),
        Some(datetime!(2026-12-11 03:00 +7)),
        Some(datetime!(2026-12-11 09:59 +7)),
        Some(datetime!(2026-12-11 10:00 +7)),
    ]);
    let r = waiting_runner(clock.clone());
    let msg = r.execute(SitemapEffect::WakeInDaylight { ticket: 4 }).await;
    assert!(matches!(msg, Some(SitemapMsg::DaylightDue(4))));
    assert_eq!(clock.reads_left(), 1, "it kept reading the clock until ten");
}

#[tokio::test]
async fn a_lost_clock_reading_keeps_waiting() {
    let clock = Script::new(&[
        Some(datetime!(2026-12-10 08:00 +7)),
        None,
        Some(datetime!(2026-12-10 10:05 +7)),
    ]);
    let msg = waiting_runner(clock)
        .execute(SitemapEffect::WakeInDaylight { ticket: 1 })
        .await;
    assert!(matches!(msg, Some(SitemapMsg::DaylightDue(1))));
}

#[tokio::test]
async fn an_unknown_local_time_calls_the_wait_off() {
    let msg = waiting_runner(Script::new(&[None]))
        .execute(SitemapEffect::WakeInDaylight { ticket: 1 })
        .await;
    assert!(matches!(msg, Some(SitemapMsg::RetryLost(1))));
}
