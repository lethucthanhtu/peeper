//! Quick controls, detection, and night vision via protocol 1.2 `settings.get` and `settings.set`.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use camdeck_bridge::proto::methods::{ControlCaps, SettingKey, SettingResult, SettingValue};
use camdeck_bridge_sdk::{RpcError, invalid_params, not_supported};
use tokio::time::Instant;

/// Default siren auto-stop duration matching `sirenStart` (`duration: 30` s).
pub const SIREN_AUTO_STOP: Duration = Duration::from_secs(30);

/// Tracks active siren deadlines per camera serial so `settings.get(siren)` clears
/// automatically once the camera's siren duration elapses.
#[derive(Debug)]
pub struct SirenTracker {
    until: Mutex<HashMap<String, Instant>>,
    duration: Duration,
}

impl Default for SirenTracker {
    fn default() -> Self {
        Self::with_duration(SIREN_AUTO_STOP)
    }
}

impl SirenTracker {
    /// Creates a tracker with a custom auto-stop duration.
    #[must_use]
    pub fn with_duration(duration: Duration) -> Self {
        Self {
            until: Mutex::new(HashMap::new()),
            duration,
        }
    }

    /// Records that the siren was started (`on == true`) or stopped (`on == false`).
    pub fn set(&self, serial: &str, on: bool) {
        let mut map = self.until.lock().unwrap_or_else(|e| e.into_inner());
        if on {
            map.insert(serial.to_string(), Instant::now() + self.duration);
        } else {
            map.remove(serial);
        }
    }

    /// True if the siren is still within its active duration; clears expired entries.
    #[must_use]
    pub fn is_active(&self, serial: &str) -> bool {
        self.is_active_at(serial, Instant::now())
    }

    #[must_use]
    pub fn is_active_at(&self, serial: &str, now: Instant) -> bool {
        let mut map = self.until.lock().unwrap_or_else(|e| e.into_inner());
        match map.get(serial).copied() {
            Some(deadline) if now < deadline => true,
            Some(_) => {
                map.remove(serial);
                false
            }
            None => false,
        }
    }
}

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

/// Verifies that a setting key is advertised by the device capabilities.
pub fn ensure_supported(caps: &ControlCaps, key: SettingKey) -> Result<(), RpcError> {
    if key.supported_by(caps) {
        Ok(())
    } else {
        Err(not_supported(format!("{key:?} setting").as_str()))
    }
}

/// Verifies that the submitted setting value has the type expected by the key.
pub fn ensure_type(key: SettingKey, value: &SettingValue) -> Result<(), RpcError> {
    if key.value_type() == value.value_type() {
        Ok(())
    } else {
        Err(invalid_params(format!(
            "invalid value type for setting {key:?}"
        )))
    }
}

/// Helper creating a successful [`SettingResult`].
#[must_use]
pub fn result(key: SettingKey, value: SettingValue) -> SettingResult {
    SettingResult { key, value }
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
    fn siren_tracker_expires_after_duration() {
        let tracker = SirenTracker::with_duration(Duration::from_secs(30));
        let t0 = Instant::now();
        tracker.set("CAM1", true);
        assert!(tracker.is_active_at("CAM1", t0 + Duration::from_secs(5)));
        assert!(!tracker.is_active_at("CAM1", t0 + Duration::from_secs(31)));
        assert!(!tracker.is_active_at("CAM1", t0 + Duration::from_secs(32)));
    }
}
