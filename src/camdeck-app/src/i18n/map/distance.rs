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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_string_has_english_and_vietnamese() {
        let pairs = [
            (pick_camera_in(Lang::En), pick_camera_in(Lang::Vi)),
            (&*saved_in(Lang::En, "12"), &*saved_in(Lang::Vi, "12")),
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
}
