//! The words of the speech analyzer's status (ADR-0079), in Settings and on a tile.

use super::{Lang, current};
use crate::state::SpeechStatus;

words!(
    /// What the status is about, before the status itself.
    title,
    title_in,
    "Speech alerts",
    "Cảnh báo tiếng nói"
);
words!(experimental, experimental_in, "Experimental", "Thử nghiệm");
words!(
    hint,
    hint_in,
    "TV or radio can cause false alerts. Only streaming cameras are analysed.",
    "TV hoặc radio có thể gây cảnh báo nhầm. Chỉ camera đang phát trực tiếp được phân tích."
);
words!(sensitivity, sensitivity_in, "Sensitivity", "Độ nhạy");
words!(
    cooldown_seconds,
    cooldown_seconds_in,
    "Cooldown (seconds)",
    "Thời gian chờ (giây)"
);
words!(high, high_in, "High", "Cao");
words!(normal, normal_in, "Normal", "Bình thường");
words!(low, low_in, "Low", "Thấp");

/// The per-camera switch label.
pub fn camera_label(camera: &str) -> String {
    format!("{camera} · {}", experimental())
}

/// "Speech alerts: Listening", for a screen reader and the tile's tip.
pub fn titled(status: SpeechStatus) -> String {
    format!("{}: {}", title(), label(status))
}

/// The status in one or two words.
pub fn label(status: SpeechStatus) -> &'static str {
    label_in(current(), status)
}

/// Same as [`label`], in a chosen language.
pub fn label_in(lang: Lang, status: SpeechStatus) -> &'static str {
    use SpeechStatus as S;
    let (en, vi) = match status {
        S::Off => ("Off", "Tắt"),
        S::NotStreaming => ("Not analysed", "Không phân tích"),
        S::Starting => ("Starting", "Đang khởi động"),
        S::Reconnecting => ("Reconnecting", "Đang kết nối lại"),
        S::Listening => ("Listening", "Đang nghe"),
        S::Speech => ("Speech", "Có tiếng nói"),
        S::Cooldown => ("Waiting", "Đang chờ"),
        S::LowQuality => ("Poor sound", "Âm thanh kém"),
        S::Degraded => ("Sound gaps", "Âm thanh bị ngắt"),
        S::NoAudio => ("No sound", "Không có âm thanh"),
        S::UnsupportedCodec => ("Not supported", "Chưa hỗ trợ"),
    };
    pick(lang, en, vi)
}

/// One sentence that says what the status means.
pub fn detail(status: SpeechStatus) -> &'static str {
    detail_in(current(), status)
}

/// Same as [`detail`], in a chosen language.
pub fn detail_in(lang: Lang, status: SpeechStatus) -> &'static str {
    use SpeechStatus as S;
    let (en, vi) = match status {
        S::Off => (
            "Speech is not analysed on this camera.",
            "Camera này không được phân tích tiếng nói.",
        ),
        S::NotStreaming => (
            "The camera is not streaming.",
            "Camera không phát trực tiếp.",
        ),
        S::Starting => (
            "Waiting for the camera's sound.",
            "Đang chờ âm thanh của camera.",
        ),
        S::Reconnecting => ("The camera is reconnecting.", "Camera đang kết nối lại."),
        S::Listening => (
            "The camera's sound is analysed for speech.",
            "Âm thanh của camera đang được phân tích để tìm tiếng nói.",
        ),
        S::Speech => (
            "The camera hears speech.",
            "Camera đang nghe thấy tiếng nói.",
        ),
        S::Cooldown => (
            "New speech does not alert until the cooldown ends.",
            "Tiếng nói mới chưa cảnh báo cho đến khi hết thời gian chờ.",
        ),
        S::LowQuality => (
            "The sound is distorted or cannot be read, so speech may be missed.",
            "Âm thanh bị méo hoặc không đọc được nên có thể bỏ sót tiếng nói.",
        ),
        S::Degraded => (
            "Parts of the sound are lost, so speech may be missed.",
            "Một phần âm thanh bị mất nên có thể bỏ sót tiếng nói.",
        ),
        S::NoAudio => ("The camera sends no audio.", "Camera không gửi âm thanh."),
        S::UnsupportedCodec => (
            "This audio format is not supported yet.",
            "Định dạng âm thanh này chưa được hỗ trợ.",
        ),
    };
    pick(lang, en, vi)
}

fn pick(lang: Lang, en: &'static str, vi: &'static str) -> &'static str {
    match lang {
        Lang::En => en,
        Lang::Vi => vi,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    const ALL: [SpeechStatus; 11] = [
        SpeechStatus::Off,
        SpeechStatus::NotStreaming,
        SpeechStatus::Starting,
        SpeechStatus::Reconnecting,
        SpeechStatus::Listening,
        SpeechStatus::Speech,
        SpeechStatus::Cooldown,
        SpeechStatus::LowQuality,
        SpeechStatus::Degraded,
        SpeechStatus::NoAudio,
        SpeechStatus::UnsupportedCodec,
    ];

    #[test]
    fn every_status_has_its_own_words_in_both_languages() {
        for lang in [Lang::En, Lang::Vi] {
            let labels: HashSet<_> = ALL.map(|s| label_in(lang, s)).into();
            let details: HashSet<_> = ALL.map(|s| detail_in(lang, s)).into();
            assert_eq!((labels.len(), details.len()), (ALL.len(), ALL.len()));
        }
        for s in ALL {
            assert_ne!(label_in(Lang::En, s), label_in(Lang::Vi, s), "{s:?}");
            assert_ne!(detail_in(Lang::En, s), detail_in(Lang::Vi, s), "{s:?}");
        }
        assert_ne!(title_in(Lang::En), title_in(Lang::Vi));
    }
}
