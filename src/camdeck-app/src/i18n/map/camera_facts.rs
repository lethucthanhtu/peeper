//! Words of the heading, field-of-view and reach rows of the open camera's card.

use crate::i18n::{Lang, current};

words!(
    /// The name of the row of the way the camera looks.
    heading,
    heading_in,
    "Heading",
    "Hướng"
);
words!(
    /// The name of the row of how wide the camera sees.
    field_of_view,
    field_of_view_in,
    "Field of view",
    "Góc nhìn"
);
words!(
    /// The name of the row of how far the camera sees.
    reach,
    reach_in,
    "Reach",
    "Tầm nhìn"
);
words!(
    /// Why: the owner gave the value.
    why_owner,
    why_owner_in,
    "You set this.",
    "Bạn đã đặt giá trị này."
);
words!(
    /// Why: the app worked the value out.
    why_auto,
    why_auto_in,
    "The app worked this out.",
    "Ứng dụng tự suy ra giá trị này."
);
words!(
    /// Why: a built-in value.
    why_default,
    why_default_in,
    "A usual value, not measured on this camera.",
    "Giá trị thường gặp, chưa đo trên camera này."
);
words!(
    /// Why: a guessed heading.
    why_guess,
    why_guess_in,
    "The app only guessed this from what moved past the camera.",
    "Ứng dụng chỉ đoán theo những gì đi qua camera."
);
words!(
    /// Why: the heading of a camera that moved is not known.
    why_moved,
    why_moved_in,
    "The camera moved, and nothing says where it looks now.",
    "Camera đã xoay và chưa có gì cho biết nó đang nhìn về đâu."
);
words!(
    /// Why: how the reach is worked out.
    why_reach,
    why_reach_in,
    "A rough rule from the camera's height, tilt and field of view.",
    "Ước lượng từ độ cao, độ nghiêng và góc nhìn của camera."
);

/// "Change heading of Gate": the screen-reader name of the heading's Change link.
pub fn change_heading(camera: &str) -> String {
    change_heading_in(current(), camera)
}

/// Same as [`change_heading`], in a chosen language.
pub fn change_heading_in(lang: Lang, camera: &str) -> String {
    match lang {
        Lang::En => format!("Change heading of {camera}"),
        Lang::Vi => format!("Đổi hướng của {camera}"),
    }
}

/// "Confirm heading of Gate": the screen-reader name of the heading's Confirm link.
pub fn confirm_heading(camera: &str) -> String {
    confirm_heading_in(current(), camera)
}

/// Same as [`confirm_heading`], in a chosen language.
pub fn confirm_heading_in(lang: Lang, camera: &str) -> String {
    match lang {
        Lang::En => format!("Confirm heading of {camera}"),
        Lang::Vi => format!("Xác nhận hướng của {camera}"),
    }
}

/// "Change field of view of Gate": the screen-reader name of the field-of-view Change link.
pub fn change_field_of_view(camera: &str) -> String {
    change_field_of_view_in(current(), camera)
}

/// Same as [`change_field_of_view`], in a chosen language.
pub fn change_field_of_view_in(lang: Lang, camera: &str) -> String {
    match lang {
        Lang::En => format!("Change field of view of {camera}"),
        Lang::Vi => format!("Đổi góc nhìn của {camera}"),
    }
}

/// "Confirm field of view of Gate": the screen-reader name of the field-of-view Confirm link.
pub fn confirm_field_of_view(camera: &str) -> String {
    confirm_field_of_view_in(current(), camera)
}

/// Same as [`confirm_field_of_view`], in a chosen language.
pub fn confirm_field_of_view_in(lang: Lang, camera: &str) -> String {
    match lang {
        Lang::En => format!("Confirm field of view of {camera}"),
        Lang::Vi => format!("Xác nhận góc nhìn của {camera}"),
    }
}

/// "Change reach of Gate": the screen-reader name of the reach Change link.
pub fn change_reach(camera: &str) -> String {
    change_reach_in(current(), camera)
}

/// Same as [`change_reach`], in a chosen language.
pub fn change_reach_in(lang: Lang, camera: &str) -> String {
    match lang {
        Lang::En => format!("Change reach of {camera}"),
        Lang::Vi => format!("Đổi tầm nhìn của {camera}"),
    }
}

/// "Confirm reach of Gate": the screen-reader name of the reach Confirm link.
pub fn confirm_reach(camera: &str) -> String {
    confirm_reach_in(current(), camera)
}

/// Same as [`confirm_reach`], in a chosen language.
pub fn confirm_reach_in(lang: Lang, camera: &str) -> String {
    match lang {
        Lang::En => format!("Confirm reach of {camera}"),
        Lang::Vi => format!("Xác nhận tầm nhìn của {camera}"),
    }
}

/// The accessible name of the field-of-view number field.
pub fn field_of_view_input(camera: &str) -> String {
    match current() {
        Lang::En => format!("Field of view for {camera}"),
        Lang::Vi => format!("Góc nhìn của {camera}"),
    }
}

/// The accessible name of the reach number field.
pub fn reach_input(camera: &str) -> String {
    match current() {
        Lang::En => format!("Reach for {camera}"),
        Lang::Vi => format!("Tầm nhìn của {camera}"),
    }
}

/// Explains that an entered field of view must be within the storage range.
pub fn field_of_view_range(min: f32, max: f32) -> String {
    match current() {
        Lang::En => format!("Enter a field of view from {min:.0}° to {max:.0}°."),
        Lang::Vi => format!("Nhập góc nhìn từ {min:.0}° đến {max:.0}°."),
    }
}

/// Explains that an entered reach must be within the storage range.
pub fn reach_range(min: f32, max: f32) -> String {
    match current() {
        Lang::En => format!("Enter a reach from {min:.0} m to {max:.0} m."),
        Lang::Vi => format!("Nhập tầm nhìn từ {min:.0} m đến {max:.0} m."),
    }
}
