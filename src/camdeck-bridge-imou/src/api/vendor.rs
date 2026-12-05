//! Imou Open Platform facts that are pure data mappings: night vision names, the alarm
//! region format, and how long a siren runs. The cloud client and the fake both use them.

use std::time::Duration;

use camdeck_bridge::proto::methods::{AreaKind, DetectionAreaValue};
use serde_json::Value;

/// How long `sirenStart` runs (its `duration` argument, in seconds).
pub const SIREN_AUTO_STOP: Duration = Duration::from_secs(30);

/// Normalizes an Imou or canonical night vision mode name to CamDeck's canonical token
/// (`smart`, `color`, `ir`, `off`).
#[must_use]
pub fn canonical_night_vision(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "smart" | "intelligent" | "smartlowlight" | "auto" => Some("smart"),
        "color" | "colour" | "fullcolor" | "full_color" | "lowlight" => Some("color"),
        "ir" | "bw" | "infrared" => Some("ir"),
        "off" => Some("off"),
        _ => None,
    }
}

/// Maps a canonical CamDeck night vision mode to the Imou Open Platform `setNightVisionMode`
/// `mode` value.
#[must_use]
pub fn imou_night_vision(mode: &str) -> Option<&'static str> {
    match canonical_night_vision(mode)? {
        "smart" => Some("Intelligent"),
        "color" => Some("FullColor"),
        "ir" => Some("Infrared"),
        "off" => Some("Off"),
        _ => None,
    }
}

/// Largest grid edge trusted from `getDeviceAlarmParam` (a row mask is a `u32`).
const REGION_MAX: u64 = 32;

fn as_u64(v: &Value) -> Option<u64> {
    v.as_u64()
        .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
}

/// Parses `row`, `column` and `region` from a `getDeviceAlarmParam` reply into a motion
/// area. Strict: `region` must hold exactly `row` comma-separated decimal masks that fit in
/// `column` bits (left column in the highest bit), or the reply is refused so nothing is
/// ever written from a misread area. See `docs/recon/detection-area.md`.
#[must_use]
pub fn parse_alarm_region(data: &Value) -> Option<DetectionAreaValue> {
    let rows = data.get("row").and_then(as_u64)?;
    let cols = data.get("column").and_then(as_u64)?;
    if !(1..=REGION_MAX).contains(&rows) || !(1..=REGION_MAX).contains(&cols) {
        return None;
    }
    let limit = (1u64 << cols) - 1;
    let masks = data
        .get("region")
        .and_then(Value::as_str)?
        .split(',')
        .map(|p| {
            p.trim()
                .parse::<u64>()
                .ok()
                .filter(|m| *m <= limit)
                .and_then(|m| u32::try_from(m).ok())
        })
        .collect::<Option<Vec<u32>>>()?;
    if u64::try_from(masks.len()).ok()? != rows {
        return None;
    }
    DetectionAreaValue::from_row_masks(
        AreaKind::Motion,
        u8::try_from(rows).ok()?,
        u8::try_from(cols).ok()?,
        &masks,
    )
}

/// The `region` value for `setDeviceAlarmRegion`: decimal row masks joined by commas.
#[must_use]
pub fn region_string(area: &DetectionAreaValue) -> Option<String> {
    let masks = area.to_row_masks()?;
    Some(
        masks
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(","),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn night_vision_mode_maps_both_directions() {
        assert_eq!(canonical_night_vision("Intelligent"), Some("smart"));
        assert_eq!(canonical_night_vision("FullColor"), Some("color"));
        assert_eq!(canonical_night_vision("Infrared"), Some("ir"));
        assert_eq!(canonical_night_vision("Off"), Some("off"));
        assert_eq!(canonical_night_vision("SmartLowLight"), Some("smart"));
        assert_eq!(canonical_night_vision("LowLight"), Some("color"));
        assert_eq!(canonical_night_vision("bogus"), None);

        assert_eq!(imou_night_vision("smart"), Some("Intelligent"));
        assert_eq!(imou_night_vision("color"), Some("FullColor"));
        assert_eq!(imou_night_vision("ir"), Some("Infrared"));
        assert_eq!(imou_night_vision("off"), Some("Off"));
        assert_eq!(imou_night_vision("bogus"), None);
    }

    #[test]
    fn alarm_region_parses_strictly_and_round_trips() {
        let data = serde_json::json!({"row": 2, "column": 3, "region": "4,3"});
        let a = parse_alarm_region(&data).unwrap();
        assert_eq!((a.rows, a.cols), (2, 3));
        assert_eq!(a.cells, "100011", "left column is the high bit");
        assert_eq!(region_string(&a).as_deref(), Some("4,3"));

        // Numbers sent as strings are accepted.
        let data = serde_json::json!({"row": "1", "column": "22", "region": "4194303"});
        assert_eq!(parse_alarm_region(&data).unwrap().cells, "1".repeat(22));

        for bad in [
            serde_json::json!({"row": 2, "column": 3, "region": "4"}),
            serde_json::json!({"row": 2, "column": 3, "region": "4,8"}),
            serde_json::json!({"row": 2, "column": 3, "region": "4,x"}),
            serde_json::json!({"row": 0, "column": 3, "region": ""}),
            serde_json::json!({"row": 1, "column": 33, "region": "1"}),
            serde_json::json!({"column": 3, "region": "1"}),
        ] {
            assert!(parse_alarm_region(&bad).is_none(), "{bad}");
        }
    }
}
