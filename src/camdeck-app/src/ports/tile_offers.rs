//! What one tile's camera offers: sound, settings, detection area and device facts.

/// What the tile's audio output can do, from the tile.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TileAudio {
    /// The stream carries no audio (yet).
    #[default]
    None,
    Ready,
    /// The sound output failed to start or broke.
    Failed,
}

/// Detection, night-vision and defence mode settings offered by a tile's camera.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OfferedSettings {
    pub sensitivity: bool,
    pub human: bool,
    pub vehicle: bool,
    pub night_vision: Vec<camdeck_core::caps::NightVisionMode>,
    pub defence_mode: bool,
}

impl OfferedSettings {
    pub fn has_detection(&self) -> bool {
        self.sensitivity || self.human || self.vehicle || self.defence_mode
    }

    pub fn is_empty(&self) -> bool {
        !self.has_detection() && self.night_vision.is_empty()
    }
}

/// What a tile's camera allows with its detection area.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AreaOffer {
    /// Shown, not written (ONVIF cell motion).
    ReadOnly,
    /// Shown and editable.
    Editable,
}

/// What the sheet shows about one tile's device.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeviceSheetInfo {
    pub model: Option<String>,
    pub firmware: Option<String>,
    /// Shown masked; never logged.
    pub serial: Option<String>,
    pub wifi_signal: Option<u8>,
    pub reboot: bool,
    pub storage: bool,
}
