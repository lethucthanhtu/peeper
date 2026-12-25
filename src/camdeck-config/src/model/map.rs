//! `[map]`: how the 2D map behaves (ADR-0088). Written only when something differs from the
//! default, so a config that never used it is unchanged and an older Peeper simply ignores the
//! table.

use serde::{Deserialize, Deserializer, Serialize};

/// `[map]`: the switches of the 2D map.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MapConfig {
    /// "Auto-turn to scan": while the Map is open, PTZ cameras with no scan yet turn by
    /// themselves to look around. Off starts no such scan and deletes nothing. A choice of this
    /// device: it is not synced.
    #[serde(deserialize_with = "lenient_auto_scan")]
    pub auto_scan: bool,
    /// Whether the Map draws the predicted paths (ADR-0078 decision 3). Off hides them; what the
    /// map learns goes on. Written only when off. A choice of this device: it is not synced.
    #[serde(
        deserialize_with = "lenient_prediction",
        skip_serializing_if = "is_default_prediction"
    )]
    pub prediction: bool,
}

impl Default for MapConfig {
    fn default() -> MapConfig {
        MapConfig {
            auto_scan: true,
            prediction: true,
        }
    }
}

impl MapConfig {
    pub(crate) fn is_default(&self) -> bool {
        *self == MapConfig::default()
    }
}

fn is_default_prediction(prediction: &bool) -> bool {
    *prediction == MapConfig::default().prediction
}

fn lenient_auto_scan<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    lenient(d, "auto_scan", MapConfig::default().auto_scan)
}

fn lenient_prediction<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    lenient(d, "prediction", MapConfig::default().prediction)
}

/// A value that is not true or false loads as the default instead of failing the whole config.
fn lenient<'de, D: Deserializer<'de>>(d: D, key: &str, default: bool) -> Result<bool, D::Error> {
    let raw = toml::Value::deserialize(d)?;
    Ok(raw.as_bool().unwrap_or_else(|| {
        // The value itself stays out of the log.
        tracing::warn!("[map] {key} ignored: not true or false");
        default
    }))
}

#[cfg(test)]
mod tests {
    use crate::model::Config;

    fn parse(text: &str) -> Config {
        toml::from_str(text).expect("parses")
    }

    fn write(config: &Config) -> String {
        toml::to_string(config).expect("serializes")
    }

    #[test]
    fn a_config_without_the_table_scans_by_itself() {
        assert!(parse("").map.auto_scan);
        assert!(parse("[map]\n").map.auto_scan);
        assert!(Config::default().map.auto_scan);
    }

    #[test]
    fn the_default_is_not_written() {
        let text = write(&Config::default());
        assert!(!text.contains("[map]"), "{text}");
    }

    #[test]
    fn switched_off_survives_a_round_trip_with_the_schema_version_untouched() {
        let mut config = Config::default();
        config.map.auto_scan = false;
        let text = write(&config);
        assert!(text.contains("[map]\nauto_scan = false"), "{text}");
        let back = parse(&text);
        assert!(!back.map.auto_scan);
        assert_eq!(back.version, crate::migrate::CURRENT);
    }

    #[test]
    fn a_key_of_a_newer_peeper_does_not_break_the_file() {
        assert!(!parse("[map]\nauto_scan = false\nlater = 3\n").map.auto_scan);
    }

    #[test]
    fn a_value_of_the_wrong_type_scans_by_itself_and_keeps_the_other_settings() {
        for bad in ["\"off\"", "0", "[]", "{ on = false }"] {
            let text = format!("[map]\nauto_scan = {bad}\n[sync]\ncloud_off = true\n");
            let config = parse(&text);
            assert!(config.map.auto_scan, "{bad}");
            assert!(config.sync.cloud_off, "{bad}: the other setting survives");
        }
    }

    #[test]
    fn a_config_without_the_key_shows_predictions() {
        assert!(Config::default().map.prediction);
        assert!(parse("").map.prediction);
        assert!(parse("[map]\n").map.prediction);
    }

    #[test]
    fn an_old_config_loads_and_saves_unchanged() {
        let old = parse("[map]\nauto_scan = false\n");
        assert!(!old.map.auto_scan);
        assert!(old.map.prediction);
        let text = write(&old);
        assert!(text.contains("[map]\nauto_scan = false"), "{text}");
        assert!(!text.contains("prediction"), "{text}");
    }

    #[test]
    fn predictions_switched_off_survive_a_round_trip_with_the_schema_version_untouched() {
        let mut config = Config::default();
        config.map.prediction = false;
        let text = write(&config);
        assert!(text.contains("prediction = false"), "{text}");
        let back = parse(&text);
        assert_eq!(back.map, config.map);
        assert_eq!(back.version, crate::migrate::CURRENT);
    }

    #[test]
    fn a_prediction_value_of_the_wrong_type_is_the_default_and_keeps_the_other_settings() {
        for bad in ["\"off\"", "0", "[]", "{ on = false }"] {
            let config = parse(&format!("[map]\nauto_scan = false\nprediction = {bad}\n"));
            assert!(config.map.prediction, "{bad}");
            assert!(!config.map.auto_scan, "{bad}: the other setting survives");
        }
    }
}
