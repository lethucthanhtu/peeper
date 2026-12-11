//! Words for "Measure turning range" on the Map screen (ADR-0074).
//!
//! Camera names are filled in by the caller. Degrees are whole numbers, rounded.

use crate::i18n::{Lang, current};
use crate::pan_measure::{Failure, Phase};
use crate::state::pan_measure::Refusal;
use camdeck_sitemap::model::PanRange;

/// Picks the words of the current language. One line per string keeps the pairs together.
macro_rules! words {
    ($(#[$doc:meta])* $name:ident, $name_in:ident, $en:expr, $vi:expr) => {
        $(#[$doc])*
        pub fn $name() -> &'static str {
            $name_in(current())
        }

        #[doc = concat!("Same as [`", stringify!($name), "`], in a chosen language.")]
        pub fn $name_in(lang: Lang) -> &'static str {
            match lang {
                Lang::En => $en,
                Lang::Vi => $vi,
            }
        }
    };
}

words!(
    /// The button that starts the question.
    measure_button,
    measure_button_in,
    "Measure turning range",
    "Đo góc xoay"
);
words!(
    /// The confirm button of the question.
    measure_yes,
    measure_yes_in,
    "Measure",
    "Đo"
);

/// The confirm question: what the camera will do and what a recording may show.
pub fn ask(name: &str) -> String {
    ask_in(current(), name)
}

/// Same as [`ask`], in a chosen language.
pub fn ask_in(lang: Lang, name: &str) -> String {
    match lang {
        Lang::En => format!(
            "Measure how far {name} turns? The camera will turn to both ends and come back. \
             Recording of that camera may show the sweep."
        ),
        Lang::Vi => format!(
            "Đo xem {name} xoay được bao xa? Camera sẽ xoay đến hai đầu rồi quay lại. \
             Bản ghi của camera đó có thể có đoạn xoay này."
        ),
    }
}

/// The hint for a PTZ camera whose range is not known yet.
pub fn unknown(name: &str) -> String {
    unknown_in(current(), name)
}

/// Same as [`unknown`], in a chosen language.
pub fn unknown_in(lang: Lang, name: &str) -> String {
    match lang {
        Lang::En => format!(
            "{name}: turning range not measured yet, so where it looks on the map is a guess."
        ),
        Lang::Vi => {
            format!("{name}: chưa đo góc xoay, nên hướng nhìn trên bản đồ chỉ là ước đoán.")
        }
    }
}

/// What is known of `range` in plain words: "Gate turns 340 degrees, left 170, right 170."
pub fn range(name: &str, range: &PanRange) -> String {
    range_in(current(), name, range)
}

/// Same as [`range`], in a chosen language.
pub fn range_in(lang: Lang, name: &str, range: &PanRange) -> String {
    let deg = |d: f32| d.round().max(0.0) as u32;
    let sides = range.left_deg.zip(range.right_deg());
    match (lang, range.full_turn, range.span_deg, sides) {
        (Lang::En, true, ..) => format!("{name} turns all the way round."),
        (Lang::Vi, true, ..) => format!("{name} xoay được trọn vòng."),
        (Lang::En, false, Some(s), Some((l, r))) => format!(
            "{name} turns {} degrees, left {}, right {}.",
            deg(s),
            deg(l),
            deg(r)
        ),
        (Lang::Vi, false, Some(s), Some((l, r))) => format!(
            "{name} xoay được {} độ, sang trái {}, sang phải {}.",
            deg(s),
            deg(l),
            deg(r)
        ),
        (Lang::En, false, Some(s), None) => format!("{name} turns {} degrees.", deg(s)),
        (Lang::Vi, false, Some(s), None) => format!("{name} xoay được {} độ.", deg(s)),
        (Lang::En, false, None, _) => {
            format!("{name}: both ends found, but not how many degrees apart.")
        }
        (Lang::Vi, false, None, _) => {
            format!("{name}: đã tìm thấy hai đầu, nhưng chưa biết cách nhau bao nhiêu độ.")
        }
    }
}

/// The progress line while `name` is measured.
pub fn progress(name: &str, phase: Option<Phase>) -> String {
    progress_in(current(), name, phase)
}

/// Same as [`progress`], in a chosen language.
pub fn progress_in(lang: Lang, name: &str, phase: Option<Phase>) -> String {
    let step = match (lang, phase) {
        (Lang::En, None) => "starting",
        (Lang::En, Some(Phase::Left)) => "turning left to the end",
        (Lang::En, Some(Phase::Right)) => "turning right to the other end",
        (Lang::En, Some(Phase::Returning)) => "coming back",
        (Lang::Vi, None) => "đang bắt đầu",
        (Lang::Vi, Some(Phase::Left)) => "đang xoay sang trái đến hết",
        (Lang::Vi, Some(Phase::Right)) => "đang xoay sang phải đến đầu kia",
        (Lang::Vi, Some(Phase::Returning)) => "đang quay lại",
    };
    match lang {
        Lang::En => format!("Measuring {name}: {step}…"),
        Lang::Vi => format!("Đang đo {name}: {step}…"),
    }
}

/// Why a measurement could not start.
pub fn refused(why: Refusal) -> &'static str {
    refused_in(current(), why)
}

/// Same as [`refused`], in a chosen language.
pub fn refused_in(lang: Lang, why: Refusal) -> &'static str {
    match (lang, why) {
        (Lang::En, Refusal::Busy) => "Another camera is being measured. Try again when it is done.",
        (Lang::En, Refusal::Scanning) => "A panorama scan is running. Try again when it is done.",
        (Lang::En, Refusal::Recording) => {
            "The camera is recording an event. Try again when it stops."
        }
        (Lang::En, Refusal::Moving) => "The camera is still moving. Try again in a moment.",
        (Lang::En, Refusal::NotOnMap) => {
            "The camera is not on the map, so the range has nowhere to go."
        }
        (Lang::En, Refusal::Unavailable) => "This camera cannot be measured now.",
        (Lang::Vi, Refusal::Busy) => "Đang đo một camera khác. Hãy thử lại khi xong.",
        (Lang::Vi, Refusal::Scanning) => "Đang quét toàn cảnh. Hãy thử lại khi xong.",
        (Lang::Vi, Refusal::Recording) => "Camera đang ghi một sự kiện. Hãy thử lại khi dừng.",
        (Lang::Vi, Refusal::Moving) => "Camera vẫn đang di chuyển. Hãy thử lại sau giây lát.",
        (Lang::Vi, Refusal::NotOnMap) => {
            "Camera không có trên bản đồ, nên không có chỗ lưu góc xoay."
        }
        (Lang::Vi, Refusal::Unavailable) => "Không đo được camera này lúc này.",
    }
}

/// Why a measurement of `name` gave no range. The camera was stopped and sent back, except
/// after someone took control of it (then it was only stopped) and when it had no picture and no
/// position (then it never moved).
pub fn failed(name: &str, why: &Failure) -> String {
    failed_in(current(), name, why)
}

/// Same as [`failed`], in a chosen language.
pub fn failed_in(lang: Lang, name: &str, why: &Failure) -> String {
    let reason = match (lang, why) {
        (Lang::En, Failure::TakenOver) => {
            return format!(
                "{name} was not measured: it stopped because you took control. \
                 The camera was not sent back."
            );
        }
        (Lang::Vi, Failure::TakenOver) => {
            return format!(
                "Chưa đo được {name}: đã dừng vì bạn điều khiển camera. \
                 Camera không được đưa về."
            );
        }
        (Lang::En, Failure::Blind) => {
            return format!(
                "{name} was not measured: no picture came from the camera and it reports no \
                 position, so there was nothing to measure by. The camera did not move."
            );
        }
        (Lang::Vi, Failure::Blind) => {
            return format!(
                "Chưa đo được {name}: camera không gửi hình và không báo vị trí nên không có \
                 gì để đo. Camera chưa xoay."
            );
        }
        (Lang::En, Failure::Timeout) => "it took too long to reach an end",
        (Lang::En, Failure::Cancelled) => "it was cancelled",
        (Lang::En, Failure::Camera(_)) => "the camera did not answer",
        (Lang::En, Failure::NoMovement) => "the camera did not seem to turn",
        (Lang::En, Failure::NoDegrees) => "neither its position nor its picture tells how far",
        (Lang::Vi, Failure::Timeout) => "mất quá lâu để đến một đầu",
        (Lang::Vi, Failure::Cancelled) => "đã bị huỷ",
        (Lang::Vi, Failure::Camera(_)) => "camera không trả lời",
        (Lang::Vi, Failure::NoMovement) => "camera có vẻ không xoay",
        (Lang::Vi, Failure::NoDegrees) => "cả vị trí lẫn hình đều không cho biết xoay bao xa",
    };
    match lang {
        Lang::En => format!("{name} was not measured: {reason}. It was sent back."),
        Lang::Vi => format!("Chưa đo được {name}: {reason}. Camera đã được đưa về."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use camdeck_sitemap::model::RangeSource;

    fn measured() -> PanRange {
        PanRange {
            left_limit: Some(-1.0),
            right_limit: Some(1.0),
            span_deg: Some(340.0),
            left_deg: Some(170.0),
            full_turn: false,
            source: RangeSource::Pictures,
        }
    }

    #[test]
    fn a_measured_range_is_said_in_plain_degrees() {
        assert_eq!(
            range_in(Lang::En, "Gate", &measured()),
            "Gate turns 340 degrees, left 170, right 170."
        );
        assert_eq!(
            range_in(Lang::Vi, "Gate", &measured()),
            "Gate xoay được 340 độ, sang trái 170, sang phải 170."
        );
    }

    #[test]
    fn a_full_turn_has_no_ends() {
        let r = PanRange::full_turn();
        assert_eq!(
            range_in(Lang::En, "Gate", &r),
            "Gate turns all the way round."
        );
        assert_eq!(range_in(Lang::Vi, "Gate", &r), "Gate xoay được trọn vòng.");
    }

    #[test]
    fn ends_without_degrees_say_so() {
        let r = PanRange {
            span_deg: None,
            left_deg: None,
            source: RangeSource::Positions,
            ..measured()
        };
        assert!(range_in(Lang::En, "Gate", &r).contains("not how many degrees"));
    }

    #[test]
    fn the_question_warns_about_the_recording() {
        for lang in [Lang::En, Lang::Vi] {
            assert!(ask_in(lang, "Gate").contains("Gate"));
        }
        assert!(ask_in(Lang::En, "Gate").contains("Recording of that camera may show the sweep"));
    }

    #[test]
    fn a_failure_says_the_camera_was_sent_back() {
        assert_eq!(
            failed_in(Lang::En, "Gate", &Failure::Timeout),
            "Gate was not measured: it took too long to reach an end. It was sent back."
        );
        assert!(failed_in(Lang::Vi, "Gate", &Failure::Cancelled).contains("đưa về"));
    }

    #[test]
    fn a_camera_with_no_picture_and_no_position_says_it_did_not_move() {
        let en = failed_in(Lang::En, "Gate", &Failure::Blind);
        assert!(en.contains("no picture"), "{en}");
        assert!(en.contains("did not move"), "{en}");
        assert!(!en.contains("sent back"), "{en}");
        let vi = failed_in(Lang::Vi, "Gate", &Failure::Blind);
        assert!(vi.contains("không gửi hình"), "{vi}");
        assert!(vi.contains("chưa xoay"), "{vi}");
        assert!(!vi.contains("đưa về"), "{vi}");
    }

    #[test]
    fn a_takeover_says_the_camera_was_not_sent_back() {
        assert_eq!(
            failed_in(Lang::En, "Gate", &Failure::TakenOver),
            "Gate was not measured: it stopped because you took control. \
             The camera was not sent back."
        );
        let en = failed_in(Lang::En, "Gate", &Failure::TakenOver);
        assert!(!en.contains("It was sent back"), "{en}");
        let vi = failed_in(Lang::Vi, "Gate", &Failure::TakenOver);
        assert!(vi.contains("không được đưa về"), "{vi}");
        assert!(!vi.contains("đã được đưa về"), "{vi}");
    }
}
