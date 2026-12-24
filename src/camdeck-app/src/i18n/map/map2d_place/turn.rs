//! Words for changing by hand the way a camera looks on the 2D map. They speak of the map and its
//! arrow, never of turning the camera: nothing here moves one.

use crate::i18n::{Lang, current};

/// The line over the map while the owner points the way a camera looks.
pub fn hint(name: &str) -> String {
    hint_in(current(), name)
}

/// Same as [`hint`], in a chosen language.
pub fn hint_in(lang: Lang, name: &str) -> String {
    match lang {
        Lang::En => format!(
            "Click the map where {name} looks. Left and Right keys turn the arrow, Enter saves, \
             Esc cancels. Only the map changes."
        ),
        Lang::Vi => format!(
            "Bấm lên bản đồ về phía {name} nhìn. Phím trái, phải để xoay mũi tên, Enter để lưu, \
             Esc để hủy. Chỉ bản đồ thay đổi."
        ),
    }
}

/// The same line for a camera that looks another way now than at its saved position.
pub fn hint_elsewhere(name: &str) -> String {
    hint_elsewhere_in(current(), name)
}

/// Same as [`hint_elsewhere`], in a chosen language.
pub fn hint_elsewhere_in(lang: Lang, name: &str) -> String {
    let line = hint_in(lang, name);
    match lang {
        Lang::En => {
            format!(
                "{line} The arrow is the heading at the saved position, not where it looks now."
            )
        }
        Lang::Vi => {
            format!("{line} Mũi tên là hướng ở vị trí đã lưu, không phải hướng đang nhìn.")
        }
    }
}

/// What a screen reader calls the arrow.
pub fn arrow(name: &str) -> String {
    arrow_in(current(), name)
}

/// Same as [`arrow`], in a chosen language.
pub fn arrow_in(lang: Lang, name: &str) -> String {
    match lang {
        Lang::En => format!("Heading of {name} on the map"),
        Lang::Vi => format!("Hướng của {name} trên bản đồ"),
    }
}

words!(
    /// What the keys do on the arrow, for a screen reader.
    keys,
    keys_in,
    "Left and Right turn the arrow by 5 degrees, with Shift by 20. Enter saves.",
    "Phím trái, phải xoay mũi tên 5 độ, kèm Shift là 20 độ. Enter để lưu."
);

/// The line over the map when the heading could not be changed.
pub fn failed(name: &str) -> String {
    failed_in(current(), name)
}

/// Same as [`failed`], in a chosen language.
pub fn failed_in(lang: Lang, name: &str) -> String {
    match lang {
        Lang::En => format!("Could not change the heading of {name}. Try again."),
        Lang::Vi => format!("Không đổi được hướng của {name}. Thử lại."),
    }
}

/// The line after the heading was changed; `facing` is the new one ("left · 270°").
pub fn changed(name: &str, facing: &str) -> String {
    changed_in(current(), name, facing)
}

/// Same as [`changed`], in a chosen language.
pub fn changed_in(lang: Lang, name: &str, facing: &str) -> String {
    match lang {
        Lang::En => format!("Heading of {name} on the map: {facing}."),
        Lang::Vi => format!("Hướng của {name} trên bản đồ: {facing}."),
    }
}

/// After it: the key that undoes the change, and for how long.
pub fn undo_keys(secs: u32) -> String {
    undo_keys_in(current(), secs)
}

/// Same as [`undo_keys`], in a chosen language.
pub fn undo_keys_in(lang: Lang, secs: u32) -> String {
    match lang {
        Lang::En => format!("Ctrl+Z undoes it for {secs} seconds."),
        Lang::Vi => format!("Bấm Ctrl+Z để hoàn tác trong {secs} giây."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_string_has_english_and_vietnamese() {
        let all = |lang| {
            [
                hint_in(lang, "Shed"),
                hint_elsewhere_in(lang, "Shed"),
                arrow_in(lang, "Shed"),
                keys_in(lang).to_owned(),
                failed_in(lang, "Shed"),
                changed_in(lang, "Shed", "90°"),
                undo_keys_in(lang, 10),
            ]
        };
        for (en, vi) in all(Lang::En).iter().zip(all(Lang::Vi).iter()) {
            assert!(!en.is_empty() && !vi.is_empty());
            assert_ne!(en, vi);
        }
    }
}
