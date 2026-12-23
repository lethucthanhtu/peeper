//! Words for a camera that is not on the 2D map yet: "Take more photos", "Place by hand", why they
//! may be off, and what the map says while the owner points at the place.

use crate::i18n::{Lang, current};

words!(
    /// The button that takes new pictures from every camera and builds the map again.
    more_photos,
    more_photos_in,
    "Take more photos",
    "Chụp thêm ảnh"
);

/// Under "Take more photos": what it does and about how long it takes.
pub fn more_photos_help(minutes: u32) -> String {
    more_photos_help_in(current(), minutes)
}

/// Same as [`more_photos_help`], in a chosen language.
pub fn more_photos_help_in(lang: Lang, minutes: u32) -> String {
    match (lang, minutes) {
        (Lang::En, 1) => "Takes new pictures from every camera, then redraws the map. Taking \
                          them moves no camera. About 1 minute."
            .to_owned(),
        (Lang::En, _) => format!(
            "Takes new pictures from every camera, then redraws the map. Taking them moves \
             no camera. About {minutes} minutes."
        ),
        (Lang::Vi, _) => format!(
            "Chụp ảnh mới từ mọi camera rồi vẽ lại bản đồ. Việc chụp không làm camera nào \
             quay. Khoảng {minutes} phút."
        ),
    }
}

words!(
    /// The button that lets the owner point at the camera's place on the map.
    by_hand,
    by_hand_in,
    "Place by hand",
    "Đặt tay"
);

words!(
    /// Under "Place by hand": what to do next.
    by_hand_help,
    by_hand_help_in,
    "Click the map to say where it is. You can change it later.",
    "Bấm lên bản đồ để chỉ vị trí. Bạn có thể đổi sau."
);

words!(
    /// Why both buttons are off: the map file is only shown.
    read_only,
    read_only_in,
    "The map is read-only.",
    "Bản đồ đang ở chế độ chỉ xem."
);

words!(
    /// Why "Take more photos" is off: a build or a camera scan runs.
    busy,
    busy_in,
    "A scan is already running.",
    "Đang có một lần quét."
);

words!(
    /// Why "Take more photos" is off: every camera is offline.
    all_offline,
    all_offline_in,
    "No camera is sending pictures.",
    "Chưa camera nào gửi hình."
);

/// The line over the map while the owner places a camera.
pub fn hint(name: &str) -> String {
    hint_in(current(), name)
}

/// Same as [`hint`], in a chosen language.
pub fn hint_in(lang: Lang, name: &str) -> String {
    match lang {
        Lang::En => {
            format!("Click the map where {name} is. Arrow keys move, Enter places, Esc cancels.")
        }
        Lang::Vi => {
            format!("Bấm lên bản đồ nơi đặt {name}. Phím mũi tên để dời, Enter để đặt, Esc để hủy.")
        }
    }
}

/// What a screen reader calls the outline of the camera being placed.
pub fn ghost(name: &str) -> String {
    ghost_in(current(), name)
}

/// Same as [`ghost`], in a chosen language.
pub fn ghost_in(lang: Lang, name: &str) -> String {
    match lang {
        Lang::En => format!("Place {name}: use arrow keys, Enter to place"),
        Lang::Vi => format!("Đặt {name}: dùng phím mũi tên, Enter để đặt"),
    }
}

/// The line over the map when the camera could not be placed.
pub fn failed(name: &str) -> String {
    failed_in(current(), name)
}

/// Same as [`failed`], in a chosen language.
pub fn failed_in(lang: Lang, name: &str) -> String {
    match lang {
        Lang::En => format!("Could not place {name}. Try again."),
        Lang::Vi => format!("Không đặt được {name}. Thử lại."),
    }
}

words!(
    /// Leaves the camera where it was.
    cancel,
    cancel_in,
    "Cancel",
    "Hủy"
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_string_has_english_and_vietnamese() {
        let all = |lang| {
            [
                more_photos_in(lang).to_owned(),
                more_photos_help_in(lang, 1),
                more_photos_help_in(lang, 2),
                by_hand_in(lang).to_owned(),
                by_hand_help_in(lang).to_owned(),
                read_only_in(lang).to_owned(),
                busy_in(lang).to_owned(),
                all_offline_in(lang).to_owned(),
                hint_in(lang, "Shed"),
                ghost_in(lang, "Shed"),
                failed_in(lang, "Shed"),
                cancel_in(lang).to_owned(),
            ]
        };
        for (en, vi) in all(Lang::En).iter().zip(all(Lang::Vi).iter()) {
            assert!(!en.is_empty() && !vi.is_empty());
            assert_ne!(en, vi);
        }
    }
}
