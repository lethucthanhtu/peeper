//! Quick controls, detection, and night vision via protocol 1.2 `settings.get` and `settings.set`.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use camdeck_bridge::proto::methods::{ControlCaps, SettingKey, SettingResult, SettingValue};
use camdeck_bridge_sdk::{RpcError, invalid_params, lock, not_supported};
use tokio::time::Instant;

use crate::api::vendor::SIREN_AUTO_STOP;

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
        let mut map = lock(&self.until);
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
        let mut map = lock(&self.until);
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
    SettingResult {
        key,
        value,
        unverified: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
