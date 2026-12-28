//! Per-camera speech analysis settings.

use std::collections::BTreeMap;

use camdeck_core::ids::DeviceId;
use serde::{Deserialize, Deserializer, Serialize};

/// Bounds and step of `cooldown_s` (ADR-0079 Decision 4). The minimum is the 10 s merge gap.
const COOLDOWN_MIN_S: u16 = 10;
const COOLDOWN_MAX_S: u16 = 600;
const COOLDOWN_STEP_S: u16 = 10;

/// `[audio]`: the S2 speech alert settings. Later audio-intelligence fields do not belong here
/// until their slices ship.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioConfig {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub cameras: BTreeMap<String, CameraAudio>,
}

impl AudioConfig {
    pub fn is_default(&self) -> bool {
        self.cameras.is_empty()
    }

    pub fn camera(&self, id: &DeviceId) -> CameraAudio {
        self.cameras.get(id.as_str()).cloned().unwrap_or_default()
    }

    pub fn set_camera(&mut self, id: &DeviceId, mut value: CameraAudio) {
        value.cooldown_s = normalise_cooldown(value.cooldown_s.into());
        if value == CameraAudio::default() {
            self.cameras.remove(id.as_str());
        } else {
            self.cameras.insert(id.as_str().to_owned(), value);
        }
    }

    /// Forgets every speech-analysis setting for a removed camera.
    pub fn remove_camera(&mut self, id: &DeviceId) {
        self.cameras.remove(id.as_str());
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CameraAudio {
    pub speech: bool,
    pub sensitivity: AudioSensitivity,
    /// Seconds between two speech alerts: `10..=600` in steps of 10.
    #[serde(deserialize_with = "lenient_cooldown")]
    pub cooldown_s: u16,
}

impl Default for CameraAudio {
    fn default() -> Self {
        Self {
            speech: false,
            sensitivity: AudioSensitivity::Normal,
            cooldown_s: 60,
        }
    }
}

/// Clamps to the allowed range, then rounds down to the step: a value between two steps never
/// silences alerts for longer than it asked for.
fn normalise_cooldown(seconds: i64) -> u16 {
    let clamped = u16::try_from(seconds.max(0))
        .unwrap_or(COOLDOWN_MAX_S)
        .clamp(COOLDOWN_MIN_S, COOLDOWN_MAX_S);
    clamped - clamped % COOLDOWN_STEP_S
}

/// Reads any integer, so one that does not fit `u16` is clamped instead of failing the whole
/// config. A value that is not an integer loads as the default.
fn lenient_cooldown<'de, D: Deserializer<'de>>(d: D) -> Result<u16, D::Error> {
    let raw = toml::Value::deserialize(d)?;
    Ok(raw.as_integer().map_or_else(
        || {
            tracing::warn!("[audio] cooldown_s ignored: not a whole number");
            CameraAudio::default().cooldown_s
        },
        normalise_cooldown,
    ))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AudioSensitivity {
    High,
    #[default]
    Normal,
    Low,
}
