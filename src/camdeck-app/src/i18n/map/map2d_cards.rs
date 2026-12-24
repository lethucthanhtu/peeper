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

/// The body of the low-confidence card: the scale is unknown, whether far parts are `dashed` for
/// it, and `names`, the cameras whose reach is the least sure.
pub fn low_body(dashed: bool, names: &[String]) -> String {
    low_body_in(current(), dashed, names)
}

/// Same as [`low_body`], in a chosen language.
pub fn low_body_in(lang: Lang, dashed: bool, names: &[String]) -> String {
    let mut body = match (lang, dashed) {
        (Lang::En, true) => {
            "The far part of every view is dashed, because the scale is unknown.".to_owned()
        }
        (Lang::En, false) => "The scale of this map is unknown.".to_owned(),
        (Lang::Vi, true) => "Phần xa của mọi vùng nhìn bị gạch đứt vì chưa rõ tỉ lệ.".to_owned(),
        (Lang::Vi, false) => "Chưa rõ tỉ lệ của bản đồ này.".to_owned(),
    };
    if let (true, Some(who)) = (dashed, listed(lang, names)) {
        body += &match lang {
            Lang::En => format!(" Peeper is least sure how far {who} can see."),
            Lang::Vi => format!(" Peeper kém chắc nhất về tầm nhìn của {who}."),
        };
    }
    body += match lang {
        Lang::En => " The scale bar is hidden.",
        Lang::Vi => " Thước đo bị ẩn.",
    };
    body
}

/// "A", "A and B", or "A, B and 3 more"; `None` without a name.
fn listed(lang: Lang, names: &[String]) -> Option<String> {
    Some(match (lang, names) {
        (_, []) => return None,
        (_, [a]) => a.clone(),
        (Lang::En, [a, b]) => format!("{a} and {b}"),
        (Lang::Vi, [a, b]) => format!("{a} và {b}"),
        (Lang::En, [a, b, more @ ..]) => format!("{a}, {b} and {} more", more.len()),
        (Lang::Vi, [a, b, more @ ..]) => format!("{a}, {b} và {} camera khác", more.len()),
    })
}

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
        ] {
            assert!(!en.is_empty() && !vi.is_empty());
            assert_ne!(en, vi);
        }
        assert_eq!(placed_in(Lang::En, 5, 7), "5/7 cameras placed");
        assert_eq!(placed_in(Lang::Vi, 5, 7), "5/7 camera đã đặt");
        assert_eq!(need_look_in(Lang::Vi, 2), "2 cần xem lại");
    }

    fn names(n: usize) -> Vec<String> {
        ["Side", "Garden", "Gate", "Porch"][..n]
            .iter()
            .map(|&s| s.to_owned())
            .collect()
    }

    #[test]
    fn the_low_card_names_one_two_or_many_cameras() {
        for (n, en, vi) in [
            (1, "how far Side can see.", "tầm nhìn của Side."),
            (2, "how far Side and Garden can see.", "của Side và Garden."),
            (
                4,
                "far Side, Garden and 2 more can",
                "Side, Garden và 2 camera khác.",
            ),
        ] {
            let body = low_body_in(Lang::En, true, &names(n));
            assert!(body.contains(en) && body.contains("dashed"), "{body}");
            let body = low_body_in(Lang::Vi, true, &names(n));
            assert!(body.contains(vi) && body.contains("gạch đứt"), "{body}");
        }
    }

    #[test]
    fn the_low_card_says_dashed_only_when_a_dashed_cone_is_drawn() {
        assert!(!low_body_in(Lang::En, true, &[]).contains("least sure"));
        assert_eq!(
            low_body_in(Lang::En, false, &names(1)),
            "The scale of this map is unknown. The scale bar is hidden."
        );
        assert_eq!(
            low_body_in(Lang::Vi, false, &names(1)),
            "Chưa rõ tỉ lệ của bản đồ này. Thước đo bị ẩn."
        );
    }
}
