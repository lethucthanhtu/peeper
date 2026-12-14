//! Words for the "Known distance to" editor of the built site map.
//!
//! Kept out of the big per-language tables, which may not grow.

use crate::i18n::{Lang, current};

words!(
    /// Shown in the camera picker before a camera is chosen.
    pick_camera,
    pick_camera_in,
    "Choose a camera",
    "Chọn camera"
);

/// "Saved: 12 m", shown for a moment after a distance is stored. `metres` is already formatted.
pub fn saved(metres: &str) -> String {
    saved_in(current(), metres)
}

/// Same as [`saved`], in a chosen language.
pub fn saved_in(lang: Lang, metres: &str) -> String {
    match lang {
        Lang::En => format!("Saved: {metres} m"),
        Lang::Vi => format!("Đã lưu: {metres} m"),
    }
}

/// Shown instead of "Saved" when a typed distance is refused. `reach` (metres, already
/// formatted) is how far from its centre the map holds cameras, when that is the reason.
pub fn not_saved(reach: Option<&str>) -> String {
    not_saved_in(current(), reach)
}

/// Same as [`not_saved`], in a chosen language.
pub fn not_saved_in(lang: Lang, reach: Option<&str>) -> String {
    match (lang, reach) {
        (Lang::En, Some(m)) => {
            format!("Not saved: the map holds cameras within {m} m of its centre.")
        }
        (Lang::En, None) => "Not saved.".to_owned(),
        (Lang::Vi, Some(m)) => {
            format!("Chưa lưu: bản đồ chỉ giữ camera trong vòng {m} m tính từ tâm.")
        }
        (Lang::Vi, None) => "Chưa lưu.".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_string_has_english_and_vietnamese() {
        let pairs = [
            (pick_camera_in(Lang::En), pick_camera_in(Lang::Vi)),
            (&*saved_in(Lang::En, "12"), &*saved_in(Lang::Vi, "12")),
            (
                &*not_saved_in(Lang::En, None),
                &*not_saved_in(Lang::Vi, None),
            ),
            (
                &*not_saved_in(Lang::En, Some("100")),
                &*not_saved_in(Lang::Vi, Some("100")),
            ),
        ];
        for (en, vi) in pairs {
            assert!(!en.is_empty() && !vi.is_empty());
            assert_ne!(en, vi);
        }
    }

    #[test]
    fn both_languages_say_the_distance_was_saved() {
        assert_eq!(pick_camera_in(Lang::En), "Choose a camera");
        assert_eq!(pick_camera_in(Lang::Vi), "Chọn camera");
        assert_eq!(saved_in(Lang::En, "12"), "Saved: 12 m");
        assert_eq!(saved_in(Lang::Vi, "12,5"), "Đã lưu: 12,5 m");
    }

    #[test]
    fn a_refused_distance_says_not_saved_and_why() {
        assert_eq!(not_saved_in(Lang::En, None), "Not saved.");
        assert_eq!(not_saved_in(Lang::Vi, None), "Chưa lưu.");
        assert_eq!(
            not_saved_in(Lang::En, Some("100")),
            "Not saved: the map holds cameras within 100 m of its centre."
        );
        assert_eq!(
            not_saved_in(Lang::Vi, Some("100")),
            "Chưa lưu: bản đồ chỉ giữ camera trong vòng 100 m tính từ tâm."
        );
    }
}
