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
