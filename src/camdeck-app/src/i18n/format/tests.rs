use std::time::{Duration, SystemTime};

use super::*;
use crate::i18n::{Lang, set_lang};

fn plus7() -> time::UtcOffset {
    time::UtcOffset::from_hms(7, 0, 0).unwrap()
}

#[test]
fn vietnamese_numbers_use_a_decimal_comma_and_english_a_point() {
    assert_eq!(decimal(Lang::Vi, 2.5, 1), "2,5");
    assert_eq!(decimal(Lang::En, 2.5, 1), "2.5");
    assert_eq!(decimal(Lang::Vi, 31.25, 0), "31");
    assert_eq!(localize_decimal(Lang::Vi, "12.5 GB"), "12,5 GB");
    assert_eq!(localize_decimal(Lang::En, "12.5 GB"), "12.5 GB");
}

#[test]
fn the_number_follows_the_active_language() {
    set_lang(Lang::Vi);
    assert_eq!(number(1.5, 1), "1,5");
    set_lang(Lang::En);
    assert_eq!(number(1.5, 1), "1.5");
    set_lang(Lang::Vi);
}

#[test]
fn dates_follow_the_language() {
    let date = time::Date::from_calendar_date(2026, time::Month::December, 10).unwrap();
    assert_eq!(date_text(Lang::Vi, date), "10/12/2026");
    assert_eq!(date_text(Lang::En, date), "Dec 10, 2026");
    let early = time::Date::from_calendar_date(2026, time::Month::March, 4).unwrap();
    assert_eq!(date_text(Lang::Vi, early), "04/03/2026");
    assert_eq!(date_text(Lang::En, early), "Mar 4, 2026");
}

#[test]
fn months_follow_the_language() {
    assert_eq!(month_text(Lang::Vi, 2026, 12), "12/2026");
    assert_eq!(month_text(Lang::Vi, 2026, 3), "03/2026");
    assert_eq!(month_text(Lang::En, 2026, 12), "Dec 2026");
    assert_eq!(month_text(Lang::En, 2026, 3), "Mar 2026");
}

#[test]
fn a_month_out_of_range_still_reads_as_numbers() {
    assert_eq!(month_text(Lang::En, 2026, 13), "13/2026");
}

#[test]
fn a_stored_timestamp_reads_as_local_date_and_time() {
    set_lang(Lang::Vi);
    // The raw form the import writes, 7 fraction digits and a Z.
    assert_eq!(
        format_datetime_at("2026-11-22T10:05:41.1234567Z", plus7()),
        "22/11/2026 17:05"
    );
    // The local day can differ from the UTC day.
    assert_eq!(
        format_datetime_at("2026-11-22T20:30:00Z", plus7()),
        "23/11/2026 03:30"
    );
    assert_eq!(
        format_datetime_at("2026-11-22T10:00:00+02:00", time::UtcOffset::UTC),
        "22/11/2026 08:00"
    );
    // Not a timestamp: shown as stored.
    assert_eq!(format_datetime_at("last Tuesday", plus7()), "last Tuesday");
    assert_eq!(format_datetime_at("", plus7()), "");
}

#[test]
fn an_english_timestamp_uses_the_english_date() {
    set_lang(Lang::En);
    assert_eq!(
        format_datetime_at("2026-12-10T10:05:00Z", plus7()),
        "Dec 10, 2026 17:05"
    );
    set_lang(Lang::Vi);
}

#[test]
fn a_clock_without_a_known_zone_says_it_is_utc() {
    let at = time::OffsetDateTime::from_unix_timestamp(1_800_000_000).unwrap();
    assert_eq!(clock_text(at, Some(plus7())), "15:00");
    assert!(clock_text(at, None).ends_with(" UTC"));
    assert_eq!(clock_text(at, None), "08:00 UTC");
}

#[test]
fn a_zoneless_timestamp_says_it_is_utc() {
    set_lang(Lang::Vi);
    assert_eq!(
        datetime_text("2026-11-22T10:05:00Z", None),
        "22/11/2026 10:05 UTC"
    );
}

#[test]
fn day_headings_keep_their_sentence_case() {
    set_lang(Lang::Vi);
    let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
    assert_eq!(alarm_day_heading(now, now), "Hôm nay");
    let yesterday = now - Duration::from_secs(86_400);
    assert_eq!(alarm_day_heading(yesterday, now), "Hôm qua");
    set_lang(Lang::En);
    assert_eq!(alarm_day_heading(now, now), "Today");
    assert_eq!(alarm_day_heading(yesterday, now), "Yesterday");
    set_lang(Lang::Vi);
}
