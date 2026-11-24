//! Owner: T2. Capability model shared by every provider.

use std::sync::Arc;
use std::time::SystemTime;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// A capability of a provider or device. `Other` covers methods that map to no
/// known capability (a bare bridge -32601).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CapabilityKind {
    Live,
    Ptz,
    Snapshot,
    Audio,
    Playback,
    Discovery,
    Events,
    Other,
}

/// Which stream of a device. Serialized as a plain string: "main", "sub" or anything else.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum StreamId {
    Main,
    Sub,
    Other(Arc<str>),
}

impl StreamId {
    pub fn as_str(&self) -> &str {
        match self {
            StreamId::Main => "main",
            StreamId::Sub => "sub",
            StreamId::Other(s) => s,
        }
    }
}

impl From<&str> for StreamId {
    fn from(s: &str) -> Self {
        match s {
            "main" => StreamId::Main,
            "sub" => StreamId::Sub,
            other => StreamId::Other(other.into()),
        }
    }
}

impl Serialize for StreamId {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for StreamId {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        String::deserialize(d).map(|s| StreamId::from(s.as_str()))
    }
}

/// Video codec. MJPEG is not supported in v1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Codec {
    H264,
    H265,
}

/// Decode-path preference, shared by config and media.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DecodeMode {
    #[default]
    Auto,
    Cpu,
}

/// An alarm kind (ADR-0016). `Other` carries the vendor's own string, lowercased, for a
/// kind this enum does not name yet.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum EventKind {
    Motion,
    Person,
    Vehicle,
    Sound,
    Doorbell,
    Other(Arc<str>),
}

impl EventKind {
    pub fn as_str(&self) -> &str {
        match self {
            EventKind::Motion => "motion",
            EventKind::Person => "person",
            EventKind::Vehicle => "vehicle",
            EventKind::Sound => "sound",
            EventKind::Doorbell => "doorbell",
            EventKind::Other(s) => s,
        }
    }
}

impl From<&str> for EventKind {
    fn from(s: &str) -> Self {
        match s {
            "motion" => EventKind::Motion,
            "person" => EventKind::Person,
            "vehicle" => EventKind::Vehicle,
            "sound" => EventKind::Sound,
            "doorbell" => EventKind::Doorbell,
            other => EventKind::Other(other.into()),
        }
    }
}

/// Reserved for v2 HTTP sources; nothing in v1 produces it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HttpKind {
    Mjpeg,
    Flv,
}

/// What one device can do. Unprobed capabilities are absent, except `live`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Capabilities {
    pub live: Option<LiveCaps>,
    pub ptz: Option<PtzCaps>,
    pub snapshot: Option<SnapshotCaps>,
    /// The UI uses `listen` to show the speaker button (ADR-0015) and `talk` to show the
    /// mic button. Providers report `talk` false; the app sets it for LAN tiles whose RTSP
    /// DESCRIBE offers a G.711 ONVIF backchannel (ADR-0017).
    pub audio: Option<AudioCaps>,
    /// v1: always None for `lan`.
    pub playback: Option<PlaybackCaps>,
    /// ADR-0016: a device with alarms also implements the `Events` trait.
    pub events: Option<EventCaps>,
    /// Capability v2 flags (ADR-0018): device controls a bridge may report.
    pub controls: ControlCaps,
    /// None = not probed yet; the UI then shows only Live.
    pub probed_at: Option<SystemTime>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LiveCaps {
    pub streams: Vec<StreamInfo>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StreamInfo {
    pub id: StreamId,
    pub codec: Option<Codec>,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PtzCaps {
    pub continuous: bool,
    pub presets: bool,
    pub absolute: bool,
    pub relative: bool,
    /// Tap a point of the picture to turn the camera towards it.
    pub tap_to_point: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SnapshotCaps {
    /// false: core encodes a decoded frame.
    pub device_side: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AudioCaps {
    pub listen: bool,
    pub talk: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PlaybackCaps {
    pub sd: bool,
    pub cloud: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EventCaps {
    pub kinds: Vec<EventKind>,
}

/// Capability v2 flags (ADR-0018). All false by default; the LAN provider reports none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ControlCaps {
    pub privacy: bool,
    pub siren: bool,
    pub alarm_light: bool,
    pub image_flip: bool,
    pub night_vision: bool,
    pub detection_sensitivity: bool,
    pub defence_mode: bool,
    pub tracking: bool,
    pub device_settings: Option<DeviceSettingsCaps>,
    pub clip_export: bool,
}

/// An on/off quick control a device may offer (bridge protocol §8.1 switch keys).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum QuickControl {
    Privacy,
    Tracking,
    Siren,
    AlarmLight,
    ImageFlip,
}

impl QuickControl {
    /// Every control, in the order a UI shows them.
    pub const ALL: [Self; 5] = [
        Self::Privacy,
        Self::Tracking,
        Self::AlarmLight,
        Self::ImageFlip,
        Self::Siren,
    ];

    /// True if `caps` flags this control.
    #[must_use]
    pub fn supported_by(self, caps: &ControlCaps) -> bool {
        match self {
            Self::Privacy => caps.privacy,
            Self::Tracking => caps.tracking,
            Self::Siren => caps.siren,
            Self::AlarmLight => caps.alarm_light,
            Self::ImageFlip => caps.image_flip,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DeviceSettingsCaps {
    pub reboot: bool,
    pub storage: bool,
    pub status_led: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeviceInfo {
    pub name: String,
    pub manufacturer: Option<String>,
    pub model: Option<String>,
    pub firmware: Option<String>,
    /// Vendor serial number, runtime only (never written to config). The app matches a LAN
    /// camera to the same camera reported by a cloud bridge by this value.
    pub serial: Option<String>,
    pub online: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stream_id_serde_is_a_plain_string() {
        assert_eq!(
            serde_json::to_string(&StreamId::Other("ch3".into())).unwrap(),
            r#""ch3""#
        );
        assert_eq!(
            serde_json::from_str::<StreamId>(r#""sub""#).unwrap(),
            StreamId::Sub
        );
        assert_eq!(
            serde_json::from_str::<DecodeMode>(r#""cpu""#).unwrap(),
            DecodeMode::Cpu
        );
    }

    #[test]
    fn main_and_codec_round_trip() {
        assert_eq!(serde_json::to_string(&StreamId::Main).unwrap(), r#""main""#);
        assert_eq!(
            serde_json::from_str::<StreamId>(r#""ch3""#).unwrap(),
            StreamId::Other("ch3".into())
        );
        assert_eq!(serde_json::to_string(&Codec::H265).unwrap(), r#""h265""#);
        assert_eq!(
            serde_json::to_string(&DecodeMode::default()).unwrap(),
            r#""auto""#
        );
    }

    #[test]
    fn quick_controls_follow_their_flag() {
        let none = ControlCaps::default();
        assert!(QuickControl::ALL.iter().all(|c| !c.supported_by(&none)));
        let some = ControlCaps {
            privacy: true,
            siren: true,
            night_vision: true,
            ..ControlCaps::default()
        };
        let on: Vec<_> = QuickControl::ALL
            .into_iter()
            .filter(|c| c.supported_by(&some))
            .collect();
        assert_eq!(on, [QuickControl::Privacy, QuickControl::Siren]);
    }
}
