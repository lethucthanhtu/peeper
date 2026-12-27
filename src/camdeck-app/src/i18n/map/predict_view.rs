//! Labels owned by the Map prediction view, separate from prediction data wording.

use crate::i18n::{Lang, current};

pub fn switch() -> &'static str {
    switch_in(current())
}

pub fn switch_in(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Prediction",
        Lang::Vi => "Dự đoán",
    }
}

pub fn panel_title() -> &'static str {
    panel_title_in(current())
}

pub fn panel_title_in(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Prediction",
        Lang::Vi => "Dự đoán",
    }
}

pub fn panel_body() -> &'static str {
    panel_body_in(current())
}

pub fn panel_body_in(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Shows where a person may go next from live camera tracks and learned paths.",
        Lang::Vi => "Hiển thị nơi một người có thể đi tiếp từ dấu vết trực tiếp và lối đi đã học.",
    }
}

pub fn about() -> &'static str {
    about_in(current())
}

pub fn about_in(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "About prediction",
        Lang::Vi => "Giải thích dự đoán",
    }
}

pub fn counts_continue() -> &'static str {
    counts_continue_in(current())
}

pub fn counts_continue_in(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Counts keep running while prediction is off.",
        Lang::Vi => "Việc đếm vẫn tiếp tục khi dự đoán đang tắt.",
    }
}

pub fn not_drawn() -> &'static str {
    not_drawn_in(current())
}

pub fn not_drawn_in(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Not drawn on the map (no position there, or no room):",
        Lang::Vi => "Không vẽ trên bản đồ (chưa có vị trí hoặc không đủ chỗ):",
    }
}
