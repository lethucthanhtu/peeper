//! Words for "Sweep PTZ cameras first" on the Map screen (ADR-0064 P1).
//!
//! Camera names are filled in by the caller; no sentence here ever holds a bare precise number,
//! only a rounded span with a confidence word.

use crate::i18n::scan::scan_start_error_in;
use crate::i18n::{Lang, current};
use crate::sitemap::sweep::Fallback;

words!(
    /// The checkbox that adds panorama scans before Build map.
    sweep_option,
    sweep_option_in,
    "Sweep PTZ cameras first",
    "Quét trước bằng camera PTZ"
);
words!(
    /// What the sweep does, under the checkbox.
    sweep_hint,
    sweep_hint_in,
    "Each PTZ camera that can be scanned turns once, one after another, to learn how far it \
     can pan. Then the map is built as usual.",
    "Mỗi camera PTZ quét được sẽ xoay một vòng, lần lượt từng chiếc, để biết nó xoay được \
     đến đâu. Sau đó bản đồ được dựng như thường lệ."
);
words!(
    /// Said under the ticked checkbox: the build button is the approval.
    sweep_consent,
    sweep_consent_in,
    "Pressing Build map with this ticked counts as your approval for this session.",
    "Nhấn Dựng bản đồ khi đã chọn mục này được tính là bạn đồng ý cho phiên này."
);
words!(
    /// Under the disabled checkbox when no camera can be swept.
    sweep_none,
    sweep_none_in,
    "No camera here can be swept, so the map is built from pictures only.",
    "Không camera nào ở đây quét được, nên bản đồ chỉ dựng từ ảnh."
);
words!(
    /// Title of the sweep in progress.
    sweep_title,
    sweep_title_in,
    "Sweeping PTZ cameras",
    "Đang quét các camera PTZ"
);
words!(
    /// The sweep ended early and the map was built from pictures.
    sweep_fallback_aborted,
    sweep_fallback_aborted_in,
    "A sweep was stopped early, so the map was built from pictures only.",
    "Một lượt quét bị dừng sớm, nên bản đồ chỉ dựng từ ảnh."
);
words!(
    /// A sweep gave no usable range.
    sweep_fallback_failed,
    sweep_fallback_failed_in,
    "A sweep did not give a usable range, so the map was built from pictures only.",
    "Một lượt quét không cho được tầm xoay dùng được, nên bản đồ chỉ dựng từ ảnh."
);

/// "Sweeping camera 2 of 3..." (`k` counts from 1).
pub fn sweep_progress(k: usize, n: usize) -> String {
    sweep_progress_in(current(), k, n)
}

/// Same as [`sweep_progress`], in a chosen language.
pub fn sweep_progress_in(lang: Lang, k: usize, n: usize) -> String {
    match lang {
        Lang::En => format!("Sweeping camera {k} of {n}..."),
        Lang::Vi => format!("Đang quét camera {k}/{n}..."),
    }
}

/// "Gate can pan about 180° (fair)." `span_deg` is rounded by the caller, `word` is the
/// confidence word.
pub fn sweep_reach(camera: &str, span_deg: u32, word: &str) -> String {
    sweep_reach_in(current(), camera, span_deg, word)
}

/// Same as [`sweep_reach`], in a chosen language.
pub fn sweep_reach_in(lang: Lang, camera: &str, span_deg: u32, word: &str) -> String {
    match lang {
        Lang::En => format!("{camera} can pan about {span_deg}° ({word})."),
        Lang::Vi => format!("{camera} xoay được khoảng {span_deg}° ({word})."),
    }
}

/// Why the last sweep fell back to pictures only.
pub fn sweep_fallback(why: Fallback) -> String {
    sweep_fallback_in(current(), why)
}

/// Same as [`sweep_fallback`], in a chosen language.
pub fn sweep_fallback_in(lang: Lang, why: Fallback) -> String {
    match why {
        Fallback::NoCamera => sweep_none_in(lang).to_owned(),
        Fallback::Refused(e) => {
            let head = match lang {
                Lang::En => "A scan could not start, so the map was built from pictures only.",
                Lang::Vi => "Một lượt quét không bắt đầu được, nên bản đồ chỉ dựng từ ảnh.",
            };
            format!("{head} {}", scan_start_error_in(lang, &e))
        }
        Fallback::Aborted(_) => sweep_fallback_aborted_in(lang).to_owned(),
        Fallback::Failed => sweep_fallback_failed_in(lang).to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::scan::{AbortReason, StartError};

    fn all(lang: Lang) -> Vec<String> {
        let mut out: Vec<String> = [
            sweep_option_in(lang),
            sweep_hint_in(lang),
            sweep_consent_in(lang),
            sweep_none_in(lang),
            sweep_title_in(lang),
            sweep_fallback_aborted_in(lang),
            sweep_fallback_failed_in(lang),
        ]
        .map(str::to_owned)
        .to_vec();
        out.push(sweep_progress_in(lang, 2, 3));
        out.push(sweep_reach_in(lang, "Gate", 180, "fair"));
        for why in [
            Fallback::NoCamera,
            Fallback::Refused(StartError::NotApproved),
            Fallback::Aborted(AbortReason::StreamLost),
            Fallback::Failed,
        ] {
            out.push(sweep_fallback_in(lang, why));
        }
        out
    }

    #[test]
    fn both_languages_have_every_sweep_string() {
        let (en, vi) = (all(Lang::En), all(Lang::Vi));
        assert_eq!(en.len(), vi.len());
        for (e, v) in en.iter().zip(&vi) {
            assert!(!e.trim().is_empty() && !v.trim().is_empty(), "{e} / {v}");
            assert_ne!(e, v, "the Vietnamese is still the English: {e}");
        }
    }

    #[test]
    fn the_reach_line_names_the_camera_and_says_about() {
        let line = sweep_reach_in(Lang::En, "Gate", 180, "fair");
        assert_eq!(line, "Gate can pan about 180° (fair).");
        assert!(sweep_reach_in(Lang::Vi, "Gate", 180, "vừa").contains("khoảng 180"));
    }
}
