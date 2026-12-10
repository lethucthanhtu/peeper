//! Words for the facing marks on the map: which way each camera looks.
//!
//! Kept out of the big per-language tables, which may not grow.

use crate::i18n::{Lang, current};

/// "facing north-east, 40 degrees", added to a camera's name for a screen reader and its tooltip.
pub fn facing(compass: &str, deg: u16) -> String {
    facing_in(current(), compass, deg)
}

/// Same as [`facing`], in a chosen language.
pub fn facing_in(lang: Lang, compass: &str, deg: u16) -> String {
    match lang {
        Lang::En => format!("facing {compass}, {deg} degrees"),
        Lang::Vi => format!("hướng {compass}, {deg} độ"),
    }
}

/// Said after a heading the build only guessed.
pub fn guessed() -> &'static str {
    guessed_in(current())
}

/// Same as [`guessed`], in a chosen language.
pub fn guessed_in(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "guessed",
        Lang::Vi => "ước đoán",
    }
}

/// "Gate moved, direction unknown": the camera turned and nothing says where it looks now.
pub fn unknown(camera: &str) -> String {
    unknown_in(current(), camera)
}

/// Same as [`unknown`], in a chosen language.
pub fn unknown_in(lang: Lang, camera: &str) -> String {
    match lang {
        Lang::En => format!("{camera} moved, direction unknown"),
        Lang::Vi => format!("{camera} đã di chuyển, chưa rõ hướng"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_languages_say_which_way_a_camera_looks() {
        assert_eq!(
            facing_in(Lang::En, "north-east", 40),
            "facing north-east, 40 degrees"
        );
        assert_eq!(facing_in(Lang::Vi, "đông bắc", 40), "hướng đông bắc, 40 độ");
        assert_eq!(guessed_in(Lang::En), "guessed");
        assert_eq!(guessed_in(Lang::Vi), "ước đoán");
    }

    #[test]
    fn both_languages_say_the_direction_is_unknown() {
        assert_eq!(
            unknown_in(Lang::En, "Gate"),
            "Gate moved, direction unknown"
        );
        assert_eq!(
            unknown_in(Lang::Vi, "Gate"),
            "Gate đã di chuyển, chưa rõ hướng"
        );
    }
}
