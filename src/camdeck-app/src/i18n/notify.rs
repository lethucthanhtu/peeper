//! The summary toast for events Peeper did not show one by one: missed while it was closed,
//! or while the PC was asleep.
//!
//! Kept out of the big per-language tables: each text needs only a count.

use super::{Lang, current};
use crate::brand::APP_NAME;
use crate::state::NotificationCenter;

/// The count as the summary shows it. It is approximate: the centre keeps at most
/// [`NotificationCenter::MAX_ALARMS`] events, and an event pushed out of it passes the dedupe
/// again if delivered again, so the count can run high. Past the cap it reads "500+" rather
/// than an exact-looking number.
fn shown(n: usize) -> String {
    let cap = NotificationCenter::MAX_ALARMS;
    if n > cap {
        format!("{cap}+")
    } else {
        n.to_string()
    }
}

/// "3 events while Peeper was closed" in the window's language.
pub fn closed_summary(n: usize) -> String {
    closed_summary_in(current(), n)
}

/// Same as [`closed_summary`], in a chosen language.
pub fn closed_summary_in(lang: Lang, n: usize) -> String {
    match lang {
        Lang::En if n == 1 => format!("1 event while {APP_NAME} was closed"),
        Lang::En => format!("{} events while {APP_NAME} was closed", shown(n)),
        Lang::Vi => format!("{} sự kiện khi {APP_NAME} đang đóng", shown(n)),
    }
}

/// "3 events while the PC was asleep" in the window's language.
pub fn asleep_summary(n: usize) -> String {
    asleep_summary_in(current(), n)
}

/// Same as [`asleep_summary`], in a chosen language.
pub fn asleep_summary_in(lang: Lang, n: usize) -> String {
    match lang {
        Lang::En if n == 1 => "1 event while the PC was asleep".to_owned(),
        Lang::En => format!("{} events while the PC was asleep", shown(n)),
        Lang::Vi => format!("{} sự kiện khi máy tính đang ngủ", shown(n)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closed_summary_keeps_the_start_up_wording() {
        assert_eq!(
            closed_summary_in(Lang::En, 3),
            "3 events while Peeper was closed"
        );
        assert_eq!(
            closed_summary_in(Lang::Vi, 3),
            "3 sự kiện khi Peeper đang đóng"
        );
    }

    #[test]
    fn asleep_summary_names_the_sleep() {
        assert_eq!(
            asleep_summary_in(Lang::En, 2),
            "2 events while the PC was asleep"
        );
        assert_eq!(
            asleep_summary_in(Lang::Vi, 2),
            "2 sự kiện khi máy tính đang ngủ"
        );
    }

    #[test]
    fn a_count_past_the_centre_cap_reads_as_a_lower_bound() {
        let cap = NotificationCenter::MAX_ALARMS;
        assert_eq!(
            asleep_summary_in(Lang::En, cap),
            "500 events while the PC was asleep"
        );
        assert_eq!(
            asleep_summary_in(Lang::En, cap + 1),
            "500+ events while the PC was asleep"
        );
        assert_eq!(
            asleep_summary_in(Lang::Vi, cap + 40),
            "500+ sự kiện khi máy tính đang ngủ"
        );
        assert_eq!(
            closed_summary_in(Lang::En, cap + 1),
            "500+ events while Peeper was closed"
        );
    }

    #[test]
    fn one_event_is_singular_in_english() {
        assert_eq!(
            closed_summary_in(Lang::En, 1),
            "1 event while Peeper was closed"
        );
        assert_eq!(
            asleep_summary_in(Lang::En, 1),
            "1 event while the PC was asleep"
        );
        assert_eq!(
            asleep_summary_in(Lang::Vi, 1),
            "1 sự kiện khi máy tính đang ngủ"
        );
    }
}
