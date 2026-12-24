//! Words for the facing marks on the map: which way each camera looks.
//!
//! Kept out of the big per-language tables, which may not grow.

use crate::i18n::{Lang, current};

/// "facing right, 90 degrees", added to a camera's name for a screen reader and its tooltip.
pub fn facing(way: &str, deg: u16) -> String {
    facing_in(current(), way, deg)
}

/// Same as [`facing`], in a chosen language.
pub fn facing_in(lang: Lang, way: &str, deg: u16) -> String {
    match lang {
        Lang::En => format!("facing {way}, {deg} degrees"),
        Lang::Vi => format!("hướng {way}, {deg} độ"),
    }
}

words!(
    /// Up on the map.
    up,
    up_in,
    "up",
    "lên"
);
words!(
    /// Right on the map.
    right,
    right_in,
    "right",
    "phải"
);
words!(
    /// Down on the map.
    down,
    down_in,
    "down",
    "xuống"
);
words!(
    /// Left on the map.
    left,
    left_in,
    "left",
    "trái"
);

/// "Facing right · 90°", the heading row of the camera card.
pub fn row(way: &str, deg: u16) -> String {
    row_in(current(), way, deg)
}

/// Same as [`row`], in a chosen language.
pub fn row_in(lang: Lang, way: &str, deg: u16) -> String {
    match lang {
        Lang::En => format!("Facing {way} · {deg}°"),
        Lang::Vi => format!("Hướng {way} · {deg}°"),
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
        assert_eq!(facing_in(Lang::En, "right", 90), "facing right, 90 degrees");
        assert_eq!(facing_in(Lang::Vi, "phải", 90), "hướng phải, 90 độ");
        assert_eq!(row_in(Lang::En, up_in(Lang::En), 40), "Facing up · 40°");
        assert_eq!(row_in(Lang::Vi, up_in(Lang::Vi), 40), "Hướng lên · 40°");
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
