//! Words of the correction popover, the Undo toast, the guess pill and the list summary of the 2D
//! map. One spelling of each word ("Hủy", never "Huỷ").

use crate::i18n::{Lang, current};

/// The popover's question: "Is the Kitchen cam indoors or outdoors?".
pub fn question(name: &str) -> String {
    question_in(current(), name)
}

/// Same as [`question`], in a chosen language.
pub fn question_in(lang: Lang, name: &str) -> String {
    match lang {
        Lang::En => format!("Is the {name} indoors or outdoors?"),
        Lang::Vi => format!("{name} ở trong nhà hay ngoài trời?"),
    }
}

words!(
    /// The popover's answer for a camera inside the house.
    indoors,
    indoors_in,
    "Indoors",
    "Trong nhà"
);

words!(
    /// The popover's answer for a camera outside the house.
    outdoors,
    outdoors_in,
    "Outdoors",
    "Ngoài trời"
);

words!(
    /// The popover button that keeps the camera as it is and closes.
    skip,
    skip_in,
    "Skip, keep as is",
    "Bỏ qua, giữ như cũ"
);

words!(
    /// The popover button that saves the chosen answer.
    confirm,
    confirm_in,
    "Confirm",
    "Xác nhận"
);

/// The pill under a camera whose place the app guessed: "Auto: outdoor".
pub fn guess(outdoor: bool) -> &'static str {
    guess_in(current(), outdoor)
}

/// Same as [`guess`], in a chosen language.
pub fn guess_in(lang: Lang, outdoor: bool) -> &'static str {
    match (lang, outdoor) {
        (Lang::En, true) => "Auto: outdoor",
        (Lang::En, false) => "Auto: indoor",
        (Lang::Vi, true) => "Tự nhận: Ngoài trời",
        (Lang::Vi, false) => "Tự nhận: Trong nhà",
    }
}

/// The guess pill for a screen reader, with the guess in it:
/// "Correct the guess for Kitchen cam: auto-detected outdoor".
pub fn guess_a11y(name: &str, outdoor: bool) -> String {
    guess_a11y_in(current(), name, outdoor)
}

/// Same as [`guess_a11y`], in a chosen language.
pub fn guess_a11y_in(lang: Lang, name: &str, outdoor: bool) -> String {
    match (lang, outdoor) {
        (Lang::En, true) => format!("Correct the guess for {name}: auto-detected outdoor"),
        (Lang::En, false) => format!("Correct the guess for {name}: auto-detected indoor"),
        (Lang::Vi, true) => format!("Sửa nhận định của {name}: tự nhận ngoài trời"),
        (Lang::Vi, false) => format!("Sửa nhận định của {name}: tự nhận trong nhà"),
    }
}

/// The first line of the toast after a correction: "Kitchen cam set to indoor.".
pub fn corrected_title(name: &str, indoor: bool) -> String {
    corrected_title_in(current(), name, indoor)
}

/// Same as [`corrected_title`], in a chosen language.
pub fn corrected_title_in(lang: Lang, name: &str, indoor: bool) -> String {
    match (lang, indoor) {
        (Lang::En, true) => format!("{name} set to indoor."),
        (Lang::En, false) => format!("{name} set to outdoor."),
        (Lang::Vi, true) => format!("Đã đặt {name} là trong nhà."),
        (Lang::Vi, false) => format!("Đã đặt {name} là ngoài trời."),
    }
}

/// Its second line: "Source changed to Owner (100%).". `owner` is the badge's word for the source.
pub fn corrected_source(owner: &str, percent: u32) -> String {
    corrected_source_in(current(), owner, percent)
}

/// Same as [`corrected_source`], in a chosen language.
pub fn corrected_source_in(lang: Lang, owner: &str, percent: u32) -> String {
    match lang {
        Lang::En => format!("Source changed to {owner} ({percent}%)."),
        Lang::Vi => format!("Nguồn đã đổi thành {owner} ({percent}%)."),
    }
}

/// How long Undo stays and what pauses that time, for a screen reader.
pub fn undo_for(secs: u32) -> String {
    undo_for_in(current(), secs)
}

/// Same as [`undo_for`], in a chosen language.
pub fn undo_for_in(lang: Lang, secs: u32) -> String {
    match lang {
        Lang::En => format!(
            "Undo available for {secs} seconds. The time stops while you point at or focus Undo."
        ),
        Lang::Vi => format!(
            "Có thể hoàn tác trong {secs} giây. Thời gian dừng khi bạn trỏ vào hoặc chọn nút Hoàn tác."
        ),
    }
}

words!(
    /// The toast button that puts the camera back as it was.
    undo,
    undo_in,
    "Undo",
    "Hoàn tác"
);

words!(
    /// The name of the list that says the map's cameras in keyboard order.
    summary_list,
    summary_list_in,
    "Map summary as a list",
    "Tóm tắt bản đồ dạng danh sách"
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_toast_names_the_camera_and_its_side() {
        let title = corrected_title_in;
        assert_eq!(title(Lang::En, "Kitchen", true), "Kitchen set to indoor.");
        assert_eq!(title(Lang::En, "Porch", false), "Porch set to outdoor.");
        assert_eq!(title(Lang::Vi, "Bếp", true), "Đã đặt Bếp là trong nhà.");
        assert_eq!(title(Lang::Vi, "Hiên", false), "Đã đặt Hiên là ngoài trời.");
    }

    #[test]
    fn the_toast_carries_the_source_and_its_percent() {
        assert_eq!(
            corrected_source_in(Lang::En, "Owner", 80),
            "Source changed to Owner (80%)."
        );
        assert_eq!(
            corrected_source_in(Lang::Vi, "Chủ nhà", 100),
            "Nguồn đã đổi thành Chủ nhà (100%)."
        );
    }

    #[test]
    fn the_time_for_undo_says_what_pauses_it() {
        assert_eq!(
            undo_for_in(Lang::En, 10),
            "Undo available for 10 seconds. The time stops while you point at or focus Undo."
        );
        assert_eq!(
            undo_for_in(Lang::Vi, 10),
            "Có thể hoàn tác trong 10 giây. Thời gian dừng khi bạn trỏ vào hoặc chọn nút Hoàn tác."
        );
    }
}
