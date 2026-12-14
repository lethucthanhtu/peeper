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

/// The toast after a correction: "Kitchen cam set to indoor. Source changed to Owner.".
pub fn corrected(name: &str, indoor: bool) -> String {
    corrected_in(current(), name, indoor)
}

/// Same as [`corrected`], in a chosen language.
pub fn corrected_in(lang: Lang, name: &str, indoor: bool) -> String {
    match (lang, indoor) {
        (Lang::En, true) => format!("{name} set to indoor. Source changed to Owner."),
        (Lang::En, false) => format!("{name} set to outdoor. Source changed to Owner."),
        (Lang::Vi, true) => format!("Đã đặt {name} là trong nhà. Nguồn đã đổi thành Chủ nhà."),
        (Lang::Vi, false) => format!("Đã đặt {name} là ngoài trời. Nguồn đã đổi thành Chủ nhà."),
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
