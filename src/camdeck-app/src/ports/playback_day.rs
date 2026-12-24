//! Local calendar days of recordings, as unix seconds.

use time::{Date, Month, OffsetDateTime, PrimitiveDateTime, Time, UtcOffset};

pub(crate) const DAY_SECS: i64 = 86_400;

pub(crate) fn local_offset() -> UtcOffset {
    OffsetDateTime::now_local().map_or(UtcOffset::UTC, OffsetDateTime::offset)
}

pub(crate) fn day_start_with_offset(day: (i32, u8, u8), offset: UtcOffset) -> i64 {
    let month = Month::try_from(day.1).unwrap_or(Month::January);
    let date = Date::from_calendar_date(day.0, month, day.2)
        .unwrap_or_else(|_| OffsetDateTime::now_utc().date());
    PrimitiveDateTime::new(date, Time::MIDNIGHT)
        .assume_offset(offset)
        .unix_timestamp()
}

/// The local UTC offset in force at `unix`, the current one when the system cannot say.
fn offset_at(unix: i64) -> UtcOffset {
    OffsetDateTime::from_unix_timestamp(unix)
        .ok()
        .and_then(|t| UtcOffset::local_offset_at(t).ok())
        .unwrap_or_else(local_offset)
}

/// The end of the local day that starts at `day_start_unix`: the local midnight of the next
/// day, so a 23 h or 25 h day (clocks changing) is not cut or padded to 86 400 s
/// (ADR-0037). The offset is the viewed day's own, not today's.
pub fn day_end_unix(day_start_unix: i64) -> i64 {
    day_end_with(day_start_unix, offset_at)
}

/// [`day_end_unix`] with the offset lookup injected: `offset_of(unix)` is the local offset
/// in force at that instant.
pub(crate) fn day_end_with(day_start_unix: i64, offset_of: impl Fn(i64) -> UtcOffset) -> i64 {
    let Ok(start) = OffsetDateTime::from_unix_timestamp(day_start_unix) else {
        return day_start_unix.saturating_add(DAY_SECS);
    };
    let date = start.to_offset(offset_of(day_start_unix)).date();
    let Some(next) = date.next_day() else {
        return day_start_unix.saturating_add(DAY_SECS);
    };
    let midnight = |offset| {
        PrimitiveDateTime::new(next, Time::MIDNIGHT)
            .assume_offset(offset)
            .unix_timestamp()
    };
    // The next midnight can sit across a clock change, so ask for the offset it has.
    let guess = midnight(offset_of(day_start_unix));
    midnight(offset_of(guess))
}

/// The calendar date `(year, month, day)` and local midnight in UTC unix seconds for a given `SystemTime`.
pub fn day_of_time(t: std::time::SystemTime) -> ((i32, u8, u8), i64) {
    let offset = local_offset();
    let odt = OffsetDateTime::from(t).to_offset(offset);
    let d = odt.date();
    let day = (d.year(), u8::from(d.month()), d.day());
    (day, day_start_with_offset(day, offset))
}
