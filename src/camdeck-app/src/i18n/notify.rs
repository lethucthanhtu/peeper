//! The summary toast for events Peeper did not show one by one: missed while it was closed,
//! or while the PC was asleep.
//!
//! Kept out of the big per-language tables: each text needs only a count.

use super::{Lang, current};
use crate::brand::APP_NAME;

/// "3 events while Peeper was closed" in the window's language.
pub fn closed_summary(n: usize) -> String {
    closed_summary_in(current(), n)
}

/// Same as [`closed_summary`], in a chosen language.
pub fn closed_summary_in(lang: Lang, n: usize) -> String {
    match lang {
        Lang::En if n == 1 => format!("1 event while {APP_NAME} was closed"),
        Lang::En => format!("{n} events while {APP_NAME} was closed"),
        Lang::Vi => format!("{n} sự kiện khi {APP_NAME} đang đóng"),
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
        Lang::En => format!("{n} events while the PC was asleep"),
        Lang::Vi => format!("{n} sự kiện khi máy tính đang ngủ"),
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
