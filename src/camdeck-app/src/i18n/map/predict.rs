//! Words of the 2D map for where a person may go next (ADR-0078 S2).
//!
//! A prediction is a guess, so no text here says that someone must be somewhere.

use crate::i18n::{Lang, current};

words!(
    /// Shown when the owner switched the prediction layer off.
    off,
    off_in,
    "Prediction is off",
    "Dự đoán đang tắt"
);
words!(
    /// Shown when story tracking is disabled in Settings.
    tracking_off,
    tracking_off_in,
    "Tracking story is off",
    "Theo dõi di chuyển đang tắt"
);
words!(
    /// Shown when the usual arrival time has passed.
    overdue,
    overdue_in,
    "Overdue",
    "Đã quá giờ"
);
words!(
    /// The band of the most probable places.
    likely,
    likely_in,
    "Likely",
    "Nhiều khả năng"
);
words!(
    /// The band of the plausible places.
    possible,
    possible_in,
    "Possible",
    "Có thể"
);
words!(
    /// The person walked out of the site.
    left_site,
    left_site_in,
    "Left the site",
    "Rời khu đất"
);
words!(
    /// The person went through a door.
    indoors,
    indoors_in,
    "Indoors",
    "Vào nhà"
);
words!(
    /// The person stopped where no camera sees them.
    standing_still,
    standing_still_in,
    "Standing still",
    "Đứng yên"
);

/// "Maybe in the blind spot near Gate": `camera` is the nearest camera's name.
pub fn blind_spot_near(camera: &str) -> String {
    blind_spot_near_in(current(), camera)
}

/// Same as [`blind_spot_near`], in a chosen language.
pub fn blind_spot_near_in(lang: Lang, camera: &str) -> String {
    match lang {
        Lang::En => format!("Maybe in the blind spot near {camera}"),
        Lang::Vi => format!("Có thể trong vùng mù gần {camera}"),
    }
}

/// "Learning 6 of 20": `k` walks seen between two cameras, of the `n` needed before a number shows.
pub fn learning(k: u32, n: u32) -> String {
    learning_in(current(), k, n)
}

/// Same as [`learning`], in a chosen language.
pub fn learning_in(lang: Lang, k: u32, n: u32) -> String {
    match lang {
        Lang::En => format!("Learning {k} of {n}"),
        Lang::Vi => format!("Đang học {k}/{n}"),
    }
}

/// "65% · 12-25 s": the share of people who take this path and the seconds they need, all rounded
/// by the caller.
pub fn share_and_window(percent: u32, lo: u32, hi: u32) -> String {
    share_and_window_in(current(), percent, lo, hi)
}

/// Same as [`share_and_window`], in a chosen language.
pub fn share_and_window_in(lang: Lang, percent: u32, lo: u32, hi: u32) -> String {
    let range = time_range(lo, hi);
    match lang {
        Lang::En => format!("{percent}% · {range} s"),
        Lang::Vi => format!("{percent}% · {range} giây"),
    }
}

/// Geometry reason in the current app language.
pub fn geometry_reason(reason: crate::story::GeometryReason) -> &'static str {
    geometry_reason_in(current(), reason)
}

pub fn geometry_reason_in(lang: Lang, reason: crate::story::GeometryReason) -> &'static str {
    use crate::story::GeometryReason;
    match (lang, reason) {
        (Lang::En, GeometryReason::ExitUnplaced) => {
            "The camera where the person was last seen is not placed"
        }
        (Lang::Vi, GeometryReason::ExitUnplaced) => {
            "Camera nơi người được nhìn thấy lần cuối chưa được đặt"
        }
        (Lang::En, GeometryReason::PoseUntrusted) => {
            "The camera position and viewing direction are not trusted"
        }
        (Lang::Vi, GeometryReason::PoseUntrusted) => {
            "Vị trí và hướng nhìn của camera chưa đủ tin cậy"
        }
        (Lang::En, GeometryReason::NoPicture) => "The camera picture is not available",
        (Lang::Vi, GeometryReason::NoPicture) => "Chưa có ảnh từ camera",
        (Lang::En, GeometryReason::ZoneOutOfRange) => {
            "This area is outside the camera's reliable view"
        }
        (Lang::Vi, GeometryReason::ZoneOutOfRange) => {
            "Khu vực này nằm ngoài phạm vi đáng tin cậy của camera"
        }
        (Lang::En, GeometryReason::Overdue) => "The usual arrival time has passed",
        (Lang::Vi, GeometryReason::Overdue) => "Đã qua thời gian đến thường lệ",
    }
}

/// "At least 8 in 10 arrive within 12-25 s": what the window means. The owner has not settled this
/// sentence yet, so it is written here and nowhere else.
pub fn window_sentence(lo: u32, hi: u32) -> String {
    window_sentence_in(current(), lo, hi)
}

/// Same as [`window_sentence`], in a chosen language.
pub fn window_sentence_in(lang: Lang, lo: u32, hi: u32) -> String {
    let range = time_range(lo, hi);
    match lang {
        Lang::En => format!("At least 8 in 10 arrive within {range} s"),
        Lang::Vi => format!("Ít nhất 8 trong 10 người đến trong khoảng {range} giây"),
    }
}

fn time_range(lo: u32, hi: u32) -> String {
    if lo == hi {
        lo.to_string()
    } else {
        format!("{lo}-{hi}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::story::GeometryReason;

    type LocalizedWord = (fn(Lang) -> &'static str, &'static str, &'static str);

    #[test]
    fn the_fixed_words_read_as_agreed_in_both_languages() {
        let words: [LocalizedWord; 6] = [
            (off_in, "Prediction is off", "Dự đoán đang tắt"),
            (likely_in, "Likely", "Nhiều khả năng"),
            (possible_in, "Possible", "Có thể"),
            (left_site_in, "Left the site", "Rời khu đất"),
            (indoors_in, "Indoors", "Vào nhà"),
            (standing_still_in, "Standing still", "Đứng yên"),
        ];
        for (word, en, vi) in words {
            assert_eq!(word(Lang::En), en);
            assert_eq!(word(Lang::Vi), vi);
        }
    }

    #[test]
    fn a_blind_spot_is_only_ever_a_maybe() {
        assert_eq!(
            blind_spot_near_in(Lang::En, "Gate"),
            "Maybe in the blind spot near Gate"
        );
        assert_eq!(
            blind_spot_near_in(Lang::Vi, "Cổng"),
            "Có thể trong vùng mù gần Cổng"
        );
    }

    #[test]
    fn learning_counts_up_to_what_is_needed() {
        assert_eq!(learning_in(Lang::En, 6, 20), "Learning 6 of 20");
        assert_eq!(learning_in(Lang::Vi, 6, 20), "Đang học 6/20");
    }

    #[test]
    fn a_known_path_shows_its_percent_and_window() {
        assert_eq!(share_and_window_in(Lang::En, 65, 12, 25), "65% · 12-25 s");
        assert_eq!(
            share_and_window_in(Lang::Vi, 65, 12, 25),
            "65% · 12-25 giây"
        );
        assert_eq!(share_and_window_in(Lang::En, 65, 8, 8), "65% · 8 s");
        assert_eq!(share_and_window_in(Lang::Vi, 65, 8, 8), "65% · 8 giây");
    }

    #[test]
    fn the_window_sentence_is_the_one_the_owner_is_asked_about() {
        assert_eq!(
            window_sentence_in(Lang::En, 12, 25),
            "At least 8 in 10 arrive within 12-25 s"
        );
        assert_eq!(
            window_sentence_in(Lang::Vi, 12, 25),
            "Ít nhất 8 trong 10 người đến trong khoảng 12-25 giây"
        );
        assert_eq!(
            window_sentence_in(Lang::En, 8, 8),
            "At least 8 in 10 arrive within 8 s"
        );
        assert_eq!(
            window_sentence_in(Lang::Vi, 8, 8),
            "Ít nhất 8 trong 10 người đến trong khoảng 8 giây"
        );
    }

    #[test]
    fn prediction_reasons_are_distinct_and_uncertain_in_both_languages() {
        let reasons = [
            GeometryReason::ExitUnplaced,
            GeometryReason::PoseUntrusted,
            GeometryReason::NoPicture,
            GeometryReason::ZoneOutOfRange,
            GeometryReason::Overdue,
        ];
        for lang in [Lang::En, Lang::Vi] {
            let mut words = vec![tracking_off_in(lang), overdue_in(lang)];
            words.extend(
                reasons
                    .into_iter()
                    .map(|reason| geometry_reason_in(lang, reason)),
            );
            for word in &words {
                assert!(!word.trim().is_empty());
                let normalized = word.to_lowercase();
                assert!(!normalized.contains("must be"));
                assert!(!normalized.contains("chắc chắn"));
            }
            for left in 0..words.len() {
                for right in left + 1..words.len() {
                    assert_ne!(words[left], words[right], "{lang:?}: {left} and {right}");
                }
            }
        }
    }

    #[test]
    fn changed_prediction_words_use_plain_language_and_settings_name() {
        assert_eq!(
            geometry_reason_in(Lang::En, GeometryReason::ExitUnplaced),
            "The camera where the person was last seen is not placed"
        );
        assert_eq!(
            geometry_reason_in(Lang::Vi, GeometryReason::ExitUnplaced),
            "Camera nơi người được nhìn thấy lần cuối chưa được đặt"
        );
        assert_eq!(
            geometry_reason_in(Lang::En, GeometryReason::PoseUntrusted),
            "The camera position and viewing direction are not trusted"
        );
        assert_eq!(
            geometry_reason_in(Lang::Vi, GeometryReason::PoseUntrusted),
            "Vị trí và hướng nhìn của camera chưa đủ tin cậy"
        );
        assert_eq!(
            geometry_reason_in(Lang::En, GeometryReason::ZoneOutOfRange),
            "This area is outside the camera's reliable view"
        );
        assert_eq!(
            geometry_reason_in(Lang::Vi, GeometryReason::ZoneOutOfRange),
            "Khu vực này nằm ngoài phạm vi đáng tin cậy của camera"
        );
        assert_eq!(tracking_off_in(Lang::En), "Tracking story is off");
        assert_eq!(tracking_off_in(Lang::Vi), "Theo dõi di chuyển đang tắt");
    }

    #[test]
    fn current_language_geometry_reason_matches_the_explicit_wrapper() {
        let _turn = crate::story::tests::serial();
        let previous = current();
        for reason in [
            GeometryReason::ExitUnplaced,
            GeometryReason::PoseUntrusted,
            GeometryReason::NoPicture,
            GeometryReason::ZoneOutOfRange,
            GeometryReason::Overdue,
        ] {
            for lang in Lang::ALL {
                crate::i18n::set_lang(*lang);
                assert_eq!(geometry_reason(reason), geometry_reason_in(*lang, reason));
            }
        }
        crate::i18n::set_lang(previous);
    }
}
