//! Per-camera speech analysis settings.

use std::collections::BTreeMap;

use camdeck_core::ids::DeviceId;
use serde::{Deserialize, Serialize};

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

    pub fn set_camera(&mut self, id: &DeviceId, value: CameraAudio) {
        if value == CameraAudio::default() {
            self.cameras.remove(id.as_str());
        } else {
            self.cameras.insert(id.as_str().to_owned(), value);
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CameraAudio {
    pub speech: bool,
    pub sensitivity: AudioSensitivity,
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AudioSensitivity {
    High,
    #[default]
    Normal,
    Low,
}
