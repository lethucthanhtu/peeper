//! Words of the card that says why "indoor or outdoor" matters for the open camera, and of the card
//! that says what the owner's answer changed. They say what the map does today: the side changes
//! how a camera is drawn, and nothing in the viewed area.

use crate::i18n::{Lang, current};

words!(
    /// The title of the card before the owner answered.
    why_title,
    why_title_in,
    "Why it matters",
    "Vì sao quan trọng"
);

words!(
    /// What the answer changes on the map, and what it does not.
    why_line,
    why_line_in,
    "Indoor and outdoor cameras are drawn differently on the map. For now, both count toward the viewed area and the blind spots.",
    "Camera trong nhà và ngoài trời được vẽ khác nhau trên bản đồ. Hiện cả hai đều được tính vào vùng nhìn và vùng mù."
);

/// Why the app guesses the side of a camera, from its estimate of how the camera is mounted.
pub fn from_mount(indoor: bool) -> &'static str {
    from_mount_in(current(), indoor)
}

/// Same as [`from_mount`], in a chosen language.
pub fn from_mount_in(lang: Lang, indoor: bool) -> &'static str {
    match (lang, indoor) {
        (Lang::En, true) => {
            "The app guesses indoor from where the camera stands and what its pictures show."
        }
        (Lang::En, false) => {
            "The app guesses outdoor from where the camera stands and what its pictures show."
        }
        (Lang::Vi, true) => "Ứng dụng đoán trong nhà dựa vào chỗ đặt và hình của camera.",
        (Lang::Vi, false) => "Ứng dụng đoán ngoài trời dựa vào chỗ đặt và hình của camera.",
    }
}

/// Why the app guesses the side of a camera, from the buildings on the map alone.
pub fn from_position(indoor: bool) -> &'static str {
    from_position_in(current(), indoor)
}

/// Same as [`from_position`], in a chosen language.
pub fn from_position_in(lang: Lang, indoor: bool) -> &'static str {
    match (lang, indoor) {
        (Lang::En, true) => {
            "The app guesses indoor because the camera stands inside a building on the map."
        }
        (Lang::En, false) => {
            "The app guesses outdoor because the camera stands outside every building on the map."
        }
        (Lang::Vi, true) => "Ứng dụng đoán trong nhà vì camera nằm trong một tòa nhà trên bản đồ.",
        (Lang::Vi, false) => {
            "Ứng dụng đoán ngoài trời vì camera nằm ngoài mọi tòa nhà trên bản đồ."
        }
    }
}

words!(
    /// The title of the card after the owner answered.
    change_title,
    change_title_in,
    "What changes",
    "Thay đổi"
);

/// What the owner's answer changed for the camera `name`, and that a later scan keeps it.
pub fn change_line(name: &str, indoor: bool) -> String {
    change_line_in(current(), name, indoor)
}

/// Same as [`change_line`], in a chosen language.
pub fn change_line_in(lang: Lang, name: &str, indoor: bool) -> String {
    let side = match (lang, indoor) {
        (Lang::En, true) => "an indoor camera",
        (Lang::En, false) => "an outdoor camera",
        (Lang::Vi, true) => "camera trong nhà",
        (Lang::Vi, false) => "camera ngoài trời",
    };
    match lang {
        Lang::En => {
            format!("{name} is now drawn as {side}. Later scans will not overwrite your choice.")
        }
        Lang::Vi => {
            format!("{name} giờ được vẽ là {side}. Lần quét sau sẽ không ghi đè lựa chọn của bạn.")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_string_has_english_and_vietnamese() {
        let pairs = [
            (why_title_in(Lang::En), why_title_in(Lang::Vi)),
            (why_line_in(Lang::En), why_line_in(Lang::Vi)),
            (change_title_in(Lang::En), change_title_in(Lang::Vi)),
        ];
        for (en, vi) in pairs {
            assert!(!en.is_empty() && !vi.is_empty());
            assert_ne!(en, vi);
        }
    }

    #[test]
    fn the_reason_names_the_side_and_what_it_came_from() {
        for reason in [from_mount_in, from_position_in] {
            assert!(reason(Lang::En, true).starts_with("The app guesses indoor "));
            assert!(reason(Lang::En, false).starts_with("The app guesses outdoor "));
            assert!(reason(Lang::Vi, true).starts_with("Ứng dụng đoán trong nhà "));
            assert!(reason(Lang::Vi, false).starts_with("Ứng dụng đoán ngoài trời "));
        }
    }

    #[test]
    fn the_change_names_the_camera_and_its_side() {
        assert_eq!(
            change_line_in(Lang::En, "Kitchen", true),
            "Kitchen is now drawn as an indoor camera. Later scans will not overwrite your choice."
        );
        assert_eq!(
            change_line_in(Lang::En, "Porch", false),
            "Porch is now drawn as an outdoor camera. Later scans will not overwrite your choice."
        );
        assert_eq!(
            change_line_in(Lang::Vi, "Bếp", true),
            "Bếp giờ được vẽ là camera trong nhà. Lần quét sau sẽ không ghi đè lựa chọn của bạn."
        );
        assert_eq!(
            change_line_in(Lang::Vi, "Hiên", false),
            "Hiên giờ được vẽ là camera ngoài trời. Lần quét sau sẽ không ghi đè lựa chọn của bạn."
        );
    }
}
