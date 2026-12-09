//! Numbers, dates and clock times written the way the active language writes them.
//!
//! Vietnamese keeps `dd/MM/yyyy` and a decimal comma; English writes `Dec 10, 2026` and a
//! decimal point. Times are shown in the PC's local zone. When Windows cannot tell the zone,
//! the text says `UTC` instead of passing UTC off as local time.

use std::time::SystemTime;

use time::{Date, OffsetDateTime, UtcOffset};

use super::{Key, Lang, current, t};

#[cfg(test)]
mod tests;

const EN_MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// Rewrites the decimal point of already formatted number text for `lang`.
pub fn localize_decimal(lang: Lang, text: &str) -> String {
    match lang {
        Lang::Vi => text.replace('.', ","),
        Lang::En => text.to_owned(),
    }
}

/// `value` with `digits` decimals and the separator of `lang`.
pub fn decimal(lang: Lang, value: f64, digits: usize) -> String {
    localize_decimal(lang, &format!("{value:.digits$}"))
}

/// [`decimal`] in the active language.
pub fn number(value: f64, digits: usize) -> String {
    decimal(current(), value, digits)
}

/// A calendar date: `10/12/2026` in Vietnamese, `Dec 10, 2026` in English.
pub fn date_text(lang: Lang, date: Date) -> String {
    let (day, month, year) = (date.day(), date.month() as usize, date.year());
    match lang {
        Lang::Vi => format!("{day:02}/{month:02}/{year}"),
        Lang::En => format!("{} {day}, {year}", EN_MONTHS[month - 1]),
    }
}

/// A month of a year: `12/2026` in Vietnamese, `Dec 2026` in English. A month outside
/// `1..=12` falls back to the numeric form rather than guessing a name.
pub fn month_text(lang: Lang, year: i32, month: u8) -> String {
    let name = usize::from(month)
        .checked_sub(1)
        .and_then(|i| EN_MONTHS.get(i));
    match (lang, name) {
        (Lang::En, Some(name)) => format!("{name} {year}"),
        _ => format!("{month:02}/{year}"),
    }
}

/// The PC's UTC offset at `at`, or `None` when the system will not say.
pub fn local_offset(at: OffsetDateTime) -> Option<UtcOffset> {
    UtcOffset::local_offset_at(at)
        .or_else(|_| UtcOffset::current_local_offset())
        .ok()
}

const UTC_MARK: &str = " UTC";

fn clock_text(at: OffsetDateTime, offset: Option<UtcOffset>) -> String {
    let shown = at.to_offset(offset.unwrap_or(UtcOffset::UTC));
    let mark = if offset.is_some() { "" } else { UTC_MARK };
    format!("{:02}:{:02}{mark}", shown.hour(), shown.minute())
}

/// Formats a `SystemTime` as local 24-hour `HH:MM` for picture timestamps and lightbox captions.
pub fn format_clock_hhmm(at: SystemTime) -> String {
    let at = OffsetDateTime::from(at);
    clock_text(at, local_offset(at))
}

fn datetime_text(rfc3339: &str, offset: Option<UtcOffset>) -> String {
    let parsed = OffsetDateTime::parse(
        rfc3339.trim(),
        &time::format_description::well_known::Rfc3339,
    );
    let Ok(at) = parsed else {
        return rfc3339.to_owned();
    };
    let shown = at.to_offset(offset.unwrap_or(UtcOffset::UTC));
    let mark = if offset.is_some() { "" } else { UTC_MARK };
    format!(
        "{} {:02}:{:02}{mark}",
        date_text(current(), shown.date()),
        shown.hour(),
        shown.minute()
    )
}

/// An RFC 3339 timestamp as local date and `HH:MM`, the way the active language writes dates.
/// Text that is not a timestamp comes back unchanged, so nothing is lost.
pub fn format_local_datetime(rfc3339: &str) -> String {
    let offset = OffsetDateTime::parse(
        rfc3339.trim(),
        &time::format_description::well_known::Rfc3339,
    )
    .ok()
    .and_then(local_offset);
    datetime_text(rfc3339, offset)
}

/// [`format_local_datetime`] for a given UTC offset.
pub fn format_datetime_at(rfc3339: &str, offset: UtcOffset) -> String {
    datetime_text(rfc3339, Some(offset))
}

/// The day group heading for an alarm: "Today", "Yesterday", or the date for older days.
pub fn alarm_day_heading(at: SystemTime, now: SystemTime) -> String {
    let at = OffsetDateTime::from(at);
    let now = OffsetDateTime::from(now);
    let offset = local_offset(now).unwrap_or(UtcOffset::UTC);
    let day = at.to_offset(offset).date();
    let today = now.to_offset(offset).date();
    if day == today {
        t(Key::NotifDayToday).to_owned()
    } else if Some(day) == today.previous_day() {
        t(Key::NotifDayYesterday).to_owned()
    } else {
        date_text(current(), day)
    }
}
