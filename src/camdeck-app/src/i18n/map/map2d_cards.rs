//! Words of the side-panel cards of the 2D map: the summary, the open camera, the tray and the
//! low-confidence card. One spelling of each word ("Hủy", never "Huỷ").

use crate::i18n::{Lang, current};

/// The summary title: "5/7 cameras placed".
pub fn placed(placed: usize, total: usize) -> String {
    placed_in(current(), placed, total)
}

/// Same as [`placed`], in a chosen language.
pub fn placed_in(lang: Lang, placed: usize, total: usize) -> String {
    match lang {
        Lang::En => format!("{placed}/{total} cameras placed"),
        Lang::Vi => format!("{placed}/{total} camera đã đặt"),
    }
}

/// The summary line under the title: "2 need a look".
pub fn need_look(n: usize) -> String {
    need_look_in(current(), n)
}

/// Same as [`need_look`], in a chosen language.
pub fn need_look_in(lang: Lang, n: usize) -> String {
    match lang {
        Lang::En => format!("{n} need a look"),
        Lang::Vi => format!("{n} cần xem lại"),
    }
}

/// One count row of the summary for a screen reader: "Good position: 3".
pub fn count_a11y(row: &str, n: usize) -> String {
    format!("{row}: {n}")
}

words!(
    /// The summary row of cameras whose place the owner set.
    good_rows,
    good_rows_in,
    "Good position",
    "Vị trí tốt"
);

words!(
    /// The summary row of cameras the app placed by itself.
    fair_rows,
    fair_rows_in,
    "Fair position",
    "Vị trí vừa"
);

words!(
    /// The summary row of cameras too unsure to draw (they wait in the tray).
    low_rows,
    low_rows_in,
    "Low position",
    "Vị trí thấp"
);

words!(
    /// The title of the card shown when the whole map is a rough guess.
    low_title,
    low_title_in,
    "Low confidence",
    "Độ tin cậy thấp"
);

words!(
    /// The body of the low-confidence card.
    low_body,
    low_body_in,
    "The cameras saw too little in common to place everything well. Places on this map may be \
     several metres off.",
    "Các camera thấy quá ít điểm chung để đặt mọi thứ cho chuẩn. Vị trí trên bản đồ này có thể \
     lệch vài mét."
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_word_has_both_languages() {
        for (en, vi) in [
            (good_rows_in(Lang::En), good_rows_in(Lang::Vi)),
            (fair_rows_in(Lang::En), fair_rows_in(Lang::Vi)),
            (low_rows_in(Lang::En), low_rows_in(Lang::Vi)),
            (low_title_in(Lang::En), low_title_in(Lang::Vi)),
            (low_body_in(Lang::En), low_body_in(Lang::Vi)),
        ] {
            assert!(!en.is_empty() && !vi.is_empty());
            assert_ne!(en, vi);
        }
        assert_eq!(placed_in(Lang::En, 5, 7), "5/7 cameras placed");
        assert_eq!(placed_in(Lang::Vi, 5, 7), "5/7 camera đã đặt");
        assert_eq!(need_look_in(Lang::Vi, 2), "2 cần xem lại");
    }
}
