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
fn day_end_with(day_start_unix: i64, offset_of: impl Fn(i64) -> UtcOffset) -> i64 {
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A fake zone like Paris: +01:00 until `change` (UTC unix), then +02:00, or the
    /// reverse for a clock that goes back.
    fn fake_zone(change: i64, before_h: i8, after_h: i8) -> impl Fn(i64) -> UtcOffset {
        move |t| UtcOffset::from_hms(if t < change { before_h } else { after_h }, 0, 0).unwrap()
    }

    #[test]
    fn a_day_ends_at_the_next_local_midnight_even_when_it_has_23_or_25_hours() {
        use time::macros::datetime;
        // Plain day, fixed offset: 24 h.
        let fixed = |_| UtcOffset::from_hms(7, 0, 0).unwrap();
        let start = day_start_with_offset((2026, 11, 24), fixed(0));
        assert_eq!(day_end_with(start, fixed), start + DAY_SECS);

        // Clocks go forward at 01:00 UTC on 2026-03-29: that local day has 23 h.
        let change = datetime!(2026-03-29 01:00 UTC).unix_timestamp();
        let zone = fake_zone(change, 1, 2);
        let start = day_start_with_offset((2026, 3, 29), zone(0));
        assert_eq!(start, datetime!(2026-03-28 23:00 UTC).unix_timestamp());
        let end = day_end_with(start, &zone);
        assert_eq!(end, datetime!(2026-03-29 22:00 UTC).unix_timestamp());
        assert_eq!(end - start, 23 * 3_600);
        // The next day starts where this one ends.
        assert_eq!(day_start_with_offset((2026, 3, 30), zone(end)), end);

        // Clocks go back at 01:00 UTC on 2026-10-25: that local day has 25 h.
        let change = datetime!(2026-10-25 01:00 UTC).unix_timestamp();
        let zone = fake_zone(change, 2, 1);
        let start = day_start_with_offset((2026, 10, 25), zone(0));
        assert_eq!(start, datetime!(2026-10-24 22:00 UTC).unix_timestamp());
        let end = day_end_with(start, &zone);
        assert_eq!(end, datetime!(2026-10-25 23:00 UTC).unix_timestamp());
        assert_eq!(end - start, 25 * 3_600);
    }
}
