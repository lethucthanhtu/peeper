//! Quick controls via protocol 1.2 `settings.get` and `settings.set`.

use camdeck_bridge::proto::methods::{ControlCaps, SettingKey, SettingResult, SettingValue};
use camdeck_bridge_sdk::{RpcError, invalid_params, not_supported};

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
