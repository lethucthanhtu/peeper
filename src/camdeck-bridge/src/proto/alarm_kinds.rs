//! Brand-agnostic hints for the wire `kind` of an alarm (`docs/recon/ezviz-alarms.md` §2).
//!
//! Each bridge maps its own numeric codes first; this is the shared fallback that reads a
//! vendor's free-text type or title ("Human detected", "crossLine", "人形检测") and returns
//! one of the core's `EventKind` strings. Order matters: the more specific kinds are tried
//! before the generic ones, so "human motion" is a person and "baby crying sound" a cry.

/// `(kind, needles)`; needles are matched lowercase as substrings.
const TEXT_HINTS: &[(&str, &[&str])] = &[
    (
        "baby_cry",
        &["babycry", "baby_cry", "baby cry", "crying", "哭"],
    ),
    (
        "doorbell",
        &[
            "doorbell",
            "door bell",
            "visitor",
            "ringing",
            "ring_",
            "intercom",
            "call",
            "门铃",
        ],
    ),
    ("face", &["face", "人脸"]),
    ("pet", &["pet", "dog", "cat_", "animal", "宠物"]),
    ("person", &["person", "human", "people", "body", "人形"]),
    (
        "storage",
        &["sdcard", "sd_card", "sd card", "storage", "hdd", "disk"],
    ),
    ("vehicle", &["vehicle", "car", "truck", "车"]),
    (
        "line_crossing",
        &[
            "crossline",
            "cross_line",
            "line cross",
            "line_cross",
            "tripwire",
            "越线",
        ],
    ),
    (
        "intrusion",
        &["intrusion", "region", "crossregion", "area", "区域入侵"],
    ),
    ("tamper", &["tamper", "cover", "mask", "shelter", "遮挡"]),
    ("scene_change", &["scene"]),
    ("video_loss", &["videoloss", "video_loss", "video loss"]),
    ("low_battery", &["battery", "电量"]),
    ("offline", &["offline", "离线"]),
    ("online", &["online", "上线"]),
    ("privacy", &["privacy", "sleep", "lens_off", "隐私"]),
    ("defence", &["defence", "defense", "disarm", "布防"]),
    ("smoke", &["smoke", "烟"]),
    ("gas", &["gas", "燃气"]),
    ("water_leak", &["water", "leak", "flood", "水浸"]),
    (
        "door_contact",
        &["magnetic", "contact", "open-close", "openclose", "门磁"],
    ),
    ("emergency", &["emergency", "sos", "panic"]),
    ("pir", &["pir"]),
    (
        "sound",
        &[
            "sound", "audio", "noise", "voice", "glass", "barking", "声音",
        ],
    ),
    ("motion", &["motion", "move", "移动"]),
];

/// The wire kind a free-text vendor type or title most likely means, or `None` when no
/// hint matches (the caller then keeps its raw code so the core shows a generic alert).
#[must_use]
pub fn kind_from_text(text: &str) -> Option<&'static str> {
    let lower = text.to_lowercase();
    if lower.trim().is_empty() {
        return None;
    }
    TEXT_HINTS
        .iter()
        .find(|(_, needles)| needles.iter().any(|n| lower.contains(n)))
        .map(|(kind, _)| *kind)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn specific_kinds_win_over_generic_ones() {
        assert_eq!(kind_from_text("Human motion"), Some("person"));
        assert_eq!(kind_from_text("humanDetect"), Some("person"));
        assert_eq!(kind_from_text("babyCry"), Some("baby_cry"));
        assert_eq!(kind_from_text("crossLine"), Some("line_crossing"));
        assert_eq!(kind_from_text("crossRegion"), Some("intrusion"));
        assert_eq!(kind_from_text("faceDetect"), Some("face"));
        assert_eq!(kind_from_text("videoMotion"), Some("motion"));
        assert_eq!(kind_from_text("audioAbnormal"), Some("sound"));
        assert_eq!(kind_from_text("Visitor ringing"), Some("doorbell"));
        assert_eq!(kind_from_text("CAR_ALARM"), Some("vehicle"));
        assert_eq!(kind_from_text("人形检测"), Some("person"));
        assert_eq!(kind_from_text("Low battery"), Some("low_battery"));
        assert_eq!(kind_from_text("SD card full"), Some("storage"));
        assert_eq!(kind_from_text("motion_alarm"), Some("motion"));
        assert_eq!(kind_from_text("Monitoring"), None);
    }

    #[test]
    fn unrelated_or_empty_text_has_no_hint() {
        assert_eq!(kind_from_text(""), None);
        assert_eq!(kind_from_text("  "), None);
        assert_eq!(kind_from_text("12345"), None);
        assert_eq!(kind_from_text("weird_vendor_code_7"), None);
    }
}
