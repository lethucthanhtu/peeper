//! The wait behind "Try again in daylight": sleeps until the next daylight hour, local time.
//!
//! It sleeps in short steps and reads the wall clock after each one, so a PC that slept through
//! the night (when the monotonic timer may stand still) still wakes at the right hour. A wait that
//! was cancelled keeps sleeping but its wake-up is ignored by the reducer (its ticket is stale).

use std::time::Duration;

use crate::preset_schedule::Clock;
use crate::sitemap::{SitemapMsg, next_daylight};

/// The longest single sleep, in runner seconds.
const STEP_S: u32 = 600;

/// Waits until the next daylight hour and answers with the wake-up `ticket`. When the local time
/// cannot be read the wait is called off, since guessing the zone could build in the dark.
pub(super) async fn wake(clock: &dyn Clock, second: Duration, ticket: u64) -> SitemapMsg {
    let Some(now) = clock.now_local() else {
        tracing::warn!("site map: the local time is unknown, the daylight build was called off");
        return SitemapMsg::RetryLost(ticket);
    };
    let due = next_daylight(now);
    let step = second * STEP_S;
    loop {
        let left = match clock.now_local() {
            Some(t) if t >= due => return SitemapMsg::DaylightDue(ticket),
            Some(t) => Duration::try_from(due - t).unwrap_or_default(),
            None => step,
        };
        tokio::time::sleep(left.min(step)).await;
    }
}
