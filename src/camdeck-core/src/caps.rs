//! Capability model shared by every provider.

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
    /// Always try the hardware decoder; a failure falls back to the CPU with a reason.
    Gpu,
    Cpu,
}

/// The live-view quality a user picks for one camera. EZVIZ and Imou cameras expose two
/// physical streams, so the choices map onto them: `Smooth` plays the sub stream, `High`
/// the main stream, and `Auto` leaves the choice to the tile size.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LiveQuality {
    #[default]
    Auto,
    Smooth,
    High,
}

impl LiveQuality {
    pub const ALL: [LiveQuality; 3] = [LiveQuality::Auto, LiveQuality::Smooth, LiveQuality::High];

    /// The stream to play. `auto` is what the tile-size rule picked; `has_sub` says whether
    /// the camera offers a sub stream at all.
    pub fn stream(self, auto: StreamId, has_sub: bool) -> StreamId {
        match self {
            LiveQuality::Auto => auto,
            LiveQuality::Smooth if has_sub => StreamId::Sub,
            LiveQuality::Smooth | LiveQuality::High => StreamId::Main,
        }
    }
}

/// An alarm kind (ADR-0016). Brand-agnostic: bridges map their vendor codes onto these
/// names. `Other` carries the vendor's raw string or code, lowercased, for a kind this enum
/// does not name yet; it is shown as a generic alert, never dropped.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum EventKind {
    Motion,
    Person,
    Vehicle,
    Pet,
    Face,
    LineCrossing,
    Intrusion,
    /// Passive-infrared body sensor.
    Pir,
    /// Loud or abnormal sound.
    Sound,
    /// Local speech analysis detected speech; it never identifies a person.
    Speech,
    BabyCry,
    Doorbell,
    /// Lens covered or the camera moved.
    Tamper,
    /// Scene change or defocus.
    SceneChange,
    VideoLoss,
    /// Door or window contact opened.
    DoorContact,
    /// Emergency or SOS button.
    Emergency,
    Smoke,
    Gas,
    WaterLeak,
    /// Battery low.
    LowBattery,
    /// SD card or storage error or full.
    Storage,
    /// Device went offline.
    Offline,
    /// Device came back online.
    Online,
    /// Privacy mode turned on or off.
    Privacy,
    /// Defence (arming) mode changed.
    Defence,
    Other(Arc<str>),
}

impl EventKind {
    /// Every named kind, in display order.
    pub const KNOWN: [EventKind; 26] = [
        EventKind::Motion,
        EventKind::Person,
        EventKind::Vehicle,
        EventKind::Pet,
        EventKind::Face,
        EventKind::LineCrossing,
        EventKind::Intrusion,
        EventKind::Pir,
        EventKind::Sound,
        EventKind::Speech,
        EventKind::BabyCry,
        EventKind::Doorbell,
        EventKind::Tamper,
        EventKind::SceneChange,
        EventKind::VideoLoss,
        EventKind::DoorContact,
        EventKind::Emergency,
        EventKind::Smoke,
        EventKind::Gas,
        EventKind::WaterLeak,
        EventKind::LowBattery,
        EventKind::Storage,
        EventKind::Offline,
        EventKind::Online,
        EventKind::Privacy,
        EventKind::Defence,
    ];

    pub fn as_str(&self) -> &str {
        match self {
            EventKind::Motion => "motion",
            EventKind::Person => "person",
            EventKind::Vehicle => "vehicle",
            EventKind::Pet => "pet",
            EventKind::Face => "face",
            EventKind::LineCrossing => "line_crossing",
            EventKind::Intrusion => "intrusion",
            EventKind::Pir => "pir",
            EventKind::Sound => "sound",
            EventKind::Speech => "speech",
            EventKind::BabyCry => "baby_cry",
            EventKind::Doorbell => "doorbell",
            EventKind::Tamper => "tamper",
            EventKind::SceneChange => "scene_change",
            EventKind::VideoLoss => "video_loss",
            EventKind::DoorContact => "door_contact",
            EventKind::Emergency => "emergency",
            EventKind::Smoke => "smoke",
            EventKind::Gas => "gas",
            EventKind::WaterLeak => "water_leak",
            EventKind::LowBattery => "low_battery",
            EventKind::Storage => "storage",
            EventKind::Offline => "offline",
            EventKind::Online => "online",
            EventKind::Privacy => "privacy",
            EventKind::Defence => "defence",
            EventKind::Other(s) => s,
        }
    }

    /// The vendor code of an unknown kind; `None` for a named kind.
    pub fn raw(&self) -> Option<&str> {
        match self {
            EventKind::Other(s) => Some(s),
            _ => None,
        }
    }

    /// The key the notification filter uses: the kind string, or `other`
    /// for every unknown vendor code.
    pub fn filter_key(&self) -> &str {
        match self {
            EventKind::Other(_) => "other",
            k => k.as_str(),
        }
    }
}

impl From<&str> for EventKind {
    fn from(s: &str) -> Self {
        EventKind::KNOWN
            .iter()
            .find(|k| k.as_str() == s)
            .cloned()
            .unwrap_or_else(|| EventKind::Other(s.into()))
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
    /// The device lists its presets with names, read-only: without `presets` it can neither
    /// go to nor change them. Lets a LAN tile borrow names from its cloud twin (ADR-0059).
    pub preset_names: bool,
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
    pub sd_card: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EventCaps {
    pub kinds: Vec<EventKind>,
}

/// Capability v2 flags (ADR-0018). All false by default; the LAN provider reports only
/// a read-only `detection_area`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ControlCaps {
    pub privacy: bool,
    pub siren: bool,
    pub alarm_light: bool,
    pub image_flip: bool,
    pub night_vision: bool,
    /// Supported night vision modes in display order (empty when `night_vision` is false).
    pub night_vision_modes: Vec<NightVisionMode>,
    pub detection_sensitivity: bool,
    pub human_detection: bool,
    pub vehicle_detection: bool,
    pub defence_mode: bool,
    pub tracking: bool,
    pub device_settings: Option<DeviceSettingsCaps>,
    pub clip_export: bool,
    /// The alert detection area can be read and written ([`crate::traits::DetectionAreas`]).
    pub detection_area: bool,
    /// With `detection_area`: the area can only be read (ONVIF cameras); writes are
    /// `NotSupported` and the app offers no editor.
    pub detection_area_read_only: bool,
}

/// Minimum motion detection sensitivity level (brand-agnostic 1..=6 scale).
pub const SENSITIVITY_MIN: u8 = 1;
/// Maximum motion detection sensitivity level (brand-agnostic 1..=6 scale).
pub const SENSITIVITY_MAX: u8 = 6;

/// Brand-agnostic night vision mode (bridge protocol §8.1 `nightVision`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NightVisionMode {
    Smart,
    Color,
    Ir,
    Off,
}

impl NightVisionMode {
    /// Every mode in canonical display order.
    pub const ALL: [Self; 4] = [Self::Smart, Self::Color, Self::Ir, Self::Off];

    /// Wire string used in `settings.get` / `settings.set`.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Smart => "smart",
            Self::Color => "color",
            Self::Ir => "ir",
            Self::Off => "off",
        }
    }

    /// Parses a canonical wire mode string (case-insensitive).
    #[must_use]
    pub fn from_wire(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "smart" | "intelligent" | "auto" => Some(Self::Smart),
            "color" | "colour" | "fullcolor" | "full_color" => Some(Self::Color),
            "ir" | "bw" | "infrared" => Some(Self::Ir),
            "off" => Some(Self::Off),
            _ => None,
        }
    }
}

/// Detection, night-vision and defence mode settings exposed through [`crate::traits::CameraSettings`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CameraSettingKey {
    DetectionSensitivity,
    HumanDetection,
    VehicleDetection,
    NightVision,
    DefenceMode,
}

impl CameraSettingKey {
    /// Every camera setting key in read order.
    pub const ALL: [Self; 5] = [
        Self::DetectionSensitivity,
        Self::HumanDetection,
        Self::VehicleDetection,
        Self::NightVision,
        Self::DefenceMode,
    ];

    /// True if `caps` flags this setting.
    #[must_use]
    pub fn supported_by(self, caps: &ControlCaps) -> bool {
        match self {
            Self::DetectionSensitivity => caps.detection_sensitivity,
            Self::HumanDetection => caps.human_detection,
            Self::VehicleDetection => caps.vehicle_detection,
            Self::NightVision => caps.night_vision,
            Self::DefenceMode => caps.defence_mode,
        }
    }
}

/// Brand-agnostic defence mode (bridge protocol §8.1 `DefenceMode`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DefenceMode {
    Home,
    Away,
    Sleep,
    Off,
}

impl DefenceMode {
    /// Every mode in canonical display order.
    pub const ALL: [Self; 4] = [Self::Off, Self::Home, Self::Away, Self::Sleep];

    /// Wire string used in `settings.get` / `settings.set`.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Home => "home",
            Self::Away => "away",
            Self::Sleep => "sleep",
            Self::Off => "off",
        }
    }

    /// Parses a canonical wire mode string (case-insensitive).
    #[must_use]
    pub fn from_wire(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "home" => Some(Self::Home),
            "away" => Some(Self::Away),
            "sleep" => Some(Self::Sleep),
            "off" => Some(Self::Off),
            _ => None,
        }
    }
}

/// Typed value of a [`CameraSettingKey`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CameraSettingValue {
    /// Motion detection sensitivity (`1..=6`).
    Sensitivity(u8),
    /// On/off toggle (human or vehicle detection).
    Switch(bool),
    /// Night vision mode.
    NightVision(NightVisionMode),
    /// Defence mode.
    DefenceMode(DefenceMode),
}

/// An on/off quick control a device may offer (bridge protocol §8.1 switch keys).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum QuickControl {
    Privacy,
    Tracking,
    Siren,
    AlarmLight,
    ImageFlip,
    /// The device's status LED.
    StatusLed,
}

impl QuickControl {
    /// Every control, in the order a UI shows them.
    pub const ALL: [Self; 6] = [
        Self::Privacy,
        Self::Tracking,
        Self::AlarmLight,
        Self::ImageFlip,
        Self::StatusLed,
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
            Self::StatusLed => caps.device_settings.is_some_and(|d| d.status_led),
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
    /// Wi-Fi signal strength in percent, when the vendor reports it.
    pub wifi_signal: Option<u8>,
}

/// State of one storage card (see [`crate::traits::Maintenance::storage`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StorageState {
    Normal,
    Unformatted,
    Formatting,
    Absent,
    Error,
}

/// One storage card of a device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StorageCard {
    pub index: u32,
    pub name: Option<String>,
    pub state: StorageState,
    pub total_bytes: Option<u64>,
    pub free_bytes: Option<u64>,
    /// Percent, while `state` is `Formatting`.
    pub format_progress: Option<u8>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_quality_picks_the_stream_and_never_asks_for_a_missing_sub() {
        use LiveQuality::*;
        assert_eq!(Auto.stream(StreamId::Sub, true), StreamId::Sub);
        assert_eq!(Auto.stream(StreamId::Main, true), StreamId::Main);
        assert_eq!(Smooth.stream(StreamId::Main, true), StreamId::Sub);
        assert_eq!(Smooth.stream(StreamId::Main, false), StreamId::Main);
        assert_eq!(High.stream(StreamId::Sub, true), StreamId::Main);
        assert_eq!(LiveQuality::default(), Auto);
    }

    #[test]
    fn live_quality_serializes_lowercase() {
        assert_eq!(
            serde_json::to_string(&LiveQuality::Smooth).unwrap(),
            "\"smooth\""
        );
        assert_eq!(
            serde_json::from_str::<LiveQuality>("\"high\"").unwrap(),
            LiveQuality::High
        );
    }

    #[test]
    fn every_named_event_kind_round_trips_through_its_string() {
        let mut seen = std::collections::HashSet::new();
        for k in EventKind::KNOWN {
            assert!(seen.insert(k.as_str().to_owned()), "duplicate {k:?}");
            assert_eq!(EventKind::from(k.as_str()), k);
            assert_eq!(k.raw(), None);
        }
        let unknown = EventKind::from("10099");
        assert_eq!(unknown, EventKind::Other("10099".into()));
        assert_eq!(unknown.raw(), Some("10099"));
    }

    #[test]
    fn speech_is_stored_and_filtered_apart_from_sound_and_person() {
        assert_eq!(EventKind::Speech.as_str(), "speech");
        assert_eq!(EventKind::Speech.filter_key(), "speech");
        for other in [EventKind::Sound, EventKind::Person] {
            assert_ne!(EventKind::Speech.as_str(), other.as_str());
            assert_ne!(EventKind::Speech.filter_key(), other.filter_key());
        }
    }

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
    fn decode_mode_round_trips_all_three_values() {
        for (mode, text) in [
            (DecodeMode::Auto, r#""auto""#),
            (DecodeMode::Gpu, r#""gpu""#),
            (DecodeMode::Cpu, r#""cpu""#),
        ] {
            assert_eq!(serde_json::to_string(&mode).unwrap(), text);
            assert_eq!(serde_json::from_str::<DecodeMode>(text).unwrap(), mode);
        }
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

    #[test]
    fn camera_settings_and_night_vision_modes_round_trip() {
        for mode in NightVisionMode::ALL {
            assert_eq!(NightVisionMode::from_wire(mode.as_str()), Some(mode));
        }
        assert_eq!(
            NightVisionMode::from_wire("Intelligent"),
            Some(NightVisionMode::Smart)
        );
        assert_eq!(
            NightVisionMode::from_wire("FullColor"),
            Some(NightVisionMode::Color)
        );
        assert_eq!(
            NightVisionMode::from_wire("Infrared"),
            Some(NightVisionMode::Ir)
        );
        assert_eq!(NightVisionMode::from_wire("unknown"), None);

        let caps = ControlCaps {
            detection_sensitivity: true,
            human_detection: true,
            night_vision: true,
            ..ControlCaps::default()
        };
        assert!(CameraSettingKey::DetectionSensitivity.supported_by(&caps));
        assert!(CameraSettingKey::HumanDetection.supported_by(&caps));
        assert!(!CameraSettingKey::VehicleDetection.supported_by(&caps));
        assert!(CameraSettingKey::NightVision.supported_by(&caps));
        assert!(!CameraSettingKey::DefenceMode.supported_by(&caps)); // defence_mode not set
    }

    #[test]
    fn defence_mode_round_trip_and_gating() {
        // DefenceMode enum round-trip
        for mode in DefenceMode::ALL {
            assert_eq!(DefenceMode::from_wire(mode.as_str()), Some(mode));
        }
        assert_eq!(DefenceMode::from_wire("unknown"), None);

        // Wire strings
        assert_eq!(DefenceMode::Home.as_str(), "home");
        assert_eq!(DefenceMode::Away.as_str(), "away");
        assert_eq!(DefenceMode::Sleep.as_str(), "sleep");
        assert_eq!(DefenceMode::Off.as_str(), "off");

        // Capability gating: DefenceMode requires defence_mode flag
        let no_defence = ControlCaps::default();
        assert!(!CameraSettingKey::DefenceMode.supported_by(&no_defence));

        let with_defence = ControlCaps {
            defence_mode: true,
            ..ControlCaps::default()
        };
        assert!(CameraSettingKey::DefenceMode.supported_by(&with_defence));
    }
}
