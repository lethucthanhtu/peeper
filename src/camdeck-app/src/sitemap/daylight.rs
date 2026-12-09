//! "Try again in daylight": when a build skipped cameras for night pictures, the owner can ask
//! for one more build at the next 10:00 local time. The wait lives for this session only and the
//! owner can cancel it or build by hand at any time.

use time::{Duration, OffsetDateTime, Time};

/// The local hour the retry runs at: late enough for full daylight all year.
pub const DAYLIGHT_HOUR: u8 = 10;

/// The retry the owner asked for, if any.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Retry {
    /// A build is waiting for the next morning.
    pub waiting: bool,
    /// The newest wake-up; an older one that fires late is ignored.
    pub(crate) ticket: u64,
}

impl Retry {
    /// Starts waiting and returns the ticket of the wake-up to ask for.
    pub(crate) fn arm(&mut self) -> u64 {
        self.ticket += 1;
        self.waiting = true;
        self.ticket
    }

    /// Whether the wake-up `ticket` is the one still waited for; it is used up if so.
    pub(crate) fn take(&mut self, ticket: u64) -> bool {
        let due = self.waiting && ticket == self.ticket;
        if due {
            self.waiting = false;
        }
        due
    }
}

/// The next `DAYLIGHT_HOUR`:00 after `now`, in the same offset: today if it is still before,
/// else tomorrow.
pub fn next_daylight(now: OffsetDateTime) -> OffsetDateTime {
    let today = now.replace_time(Time::MIDNIGHT + Duration::hours(i64::from(DAYLIGHT_HOUR)));
    if today > now {
        today
    } else {
        today + Duration::days(1)
    }
}

#[cfg(test)]
mod tests;
