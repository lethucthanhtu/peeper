//! Config model (config.toml).
//!
//! No field holds a secret: secrets live only in Windows Credential Manager (arch §6.2).
//! Unknown keys are tolerated (no `deny_unknown_fields`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use camdeck_core::area::{DetectionArea, DetectionZone};
use camdeck_core::caps::{DecodeMode, LiveQuality};
use camdeck_core::ids::{DeviceId, PresetKey, ProviderId};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::areas::{Area, MapPoint, sanitize_areas};
use crate::migrate::CURRENT;

mod map;
pub use map::MapConfig;
mod sync;
pub use sync::{CameraAccount, ModeChoice, RecoveryMode, SyncConfig};

fn current_version() -> u32 {
    CURRENT
}

/// `<DataDir>\config.toml`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub version: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub log_level: Option<String>,
    pub ui: UiConfig,
    pub camera: Vec<CameraConfig>,
    pub media: MediaConfig,
    pub snapshots: SnapshotConfig,
    pub recordings: RecordingConfig,
    pub notifications: NotificationConfig,
    pub gamepad: GamepadConfig,
    #[serde(
        skip_serializing_if = "ShortcutsConfig::is_empty",
        deserialize_with = "lenient_shortcuts"
    )]
    pub shortcuts: ShortcutsConfig,
    pub updates: UpdatesConfig,
    pub performance: PerformanceConfig,
    pub mcp: McpConfig,
    /// Local mode switch of the Peeper account (ADR-0051). Absent means the default.
    #[serde(skip_serializing_if = "SyncConfig::is_default")]
    pub sync: SyncConfig,
    pub detection: DetectionConfig,
    /// Per-camera speech analysis opt-ins (ADR-0079 S2), absent means off.
    #[serde(skip_serializing_if = "AudioConfig::is_default")]
    pub audio: AudioConfig,
    /// The switches of the 2D map (ADR-0088). Absent means the default.
    #[serde(skip_serializing_if = "MapConfig::is_default")]
    pub map: MapConfig,
    pub bridges: BTreeMap<String, BridgeConfig>,
    /// The cloud account of each bridge camera: `device_id -> account`. Kept with the bridge
    /// accounts, from the file, never from the app state (ADR-0084).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub camera_accounts: BTreeMap<String, CameraAccount>,
    /// User-assigned PTZ preset names: `device_id -> (preset_id -> name)`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub preset_names: BTreeMap<String, BTreeMap<String, String>>,
    /// Per-camera live quality: `device_id -> quality`. Absent means `Auto`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub live_quality: BTreeMap<String, LiveQuality>,
    /// Per-camera scheduled PTZ presets: `device_id -> schedule`.
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "lenient_schedules"
    )]
    pub preset_schedules: BTreeMap<String, CameraPresetSchedule>,
    /// Per-preset detection areas for Peeper's own detection: `device_id -> (preset_id ->
    /// area)`. Never written to the camera. Invalid entries are dropped on load.
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "lenient_preset_areas"
    )]
    pub preset_areas: BTreeMap<String, BTreeMap<String, PresetArea>>,
    /// Cameras whose own detection area follows the preset area after a preset move
    /// (ADR-0027, opt-in). Off for every camera not listed.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub preset_area_sync: BTreeSet<String>,
    /// User-defined camera areas (ADR-0060). Each camera appears in at most one area.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "lenient_areas"
    )]
    pub areas: Vec<Area>,
    /// Saved 2D sketch map marker positions (`device_id` -> logical map coordinates, v2 schema,
    /// ADR-0060 addendum). Cameras absent here use deterministic auto-placement inside their area.
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "lenient_map_cameras"
    )]
    pub map_cameras: BTreeMap<String, MapPoint>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            version: CURRENT,
            log_level: None,
            ui: UiConfig::default(),
            camera: Vec::new(),
            media: MediaConfig::default(),
            snapshots: SnapshotConfig::default(),
            recordings: RecordingConfig::default(),
            notifications: NotificationConfig::default(),
            gamepad: GamepadConfig::default(),
            shortcuts: ShortcutsConfig::default(),
            updates: UpdatesConfig::default(),
            performance: PerformanceConfig::default(),
            mcp: McpConfig::default(),
            sync: SyncConfig::default(),
            detection: DetectionConfig::default(),
            audio: AudioConfig::default(),
            map: MapConfig::default(),
            bridges: BTreeMap::new(),
            camera_accounts: BTreeMap::new(),
            preset_names: BTreeMap::new(),
            live_quality: BTreeMap::new(),
            preset_schedules: BTreeMap::new(),
            preset_areas: BTreeMap::new(),
            preset_area_sync: BTreeSet::new(),
            areas: Vec::new(),
            map_cameras: BTreeMap::new(),
        }
    }
}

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

/// `[updates]`: the check for a newer Peeper (ADR-0024).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdatesConfig {
    /// Check at start-up and every six hours (ADR-0039).
    pub auto_check: bool,
    /// Download a found update in the background so it is ready to install (ADR-0039).
    pub auto_download: bool,
    /// Unix time of the last check that reached GitHub. Absent until one did.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_check: Option<i64>,
    /// The release the user chose to skip. Automatic checks stay quiet about it and older
    /// ones; a newer release is offered again (ADR-0039).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skipped: Option<String>,
}

impl Default for UpdatesConfig {
    fn default() -> Self {
        UpdatesConfig {
            auto_check: true,
            auto_download: true,
            last_check: None,
            skipped: None,
        }
    }
}

/// `[performance]`: how much of the machine Peeper may use (ADR-0034).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PerformanceConfig {
    /// Eco mode: sub streams for Auto quality, capped redraws, the Saver detection preset and
    /// no decoding for cameras nobody is watching while the window is hidden. Alarms keep working.
    pub eco: bool,
}

/// `[mcp]`: letting AI agents use Peeper over MCP (ADR-0038, ADR-0047). Peeper serves the tools
/// itself over Streamable HTTP on `127.0.0.1:http_port`, with a bearer token. Every switch is off by
/// default. The token is never here: it lives in the Credential Manager (ADR-0047).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct McpConfig {
    /// Which MCP requests need the user's confirmation. An unknown value means `Control`, never
    /// `Never`: a hand-edited or newer file must not silently switch the question off.
    #[serde(deserialize_with = "lenient_confirmation")]
    pub confirmation: McpConfirmation,
    /// Read-only tools: status, camera list, snapshots, recent alarms, update status. Also starts
    /// the loopback HTTP server.
    pub allow: bool,
    /// Tools that change something (focus, layout, recording, Eco, detection, PTZ). They also need
    /// `allow`.
    pub control: bool,
    /// Kept only for the one-time migration from the stdio helper (ADR-0047 addendum): Peeper
    /// writes it equal to `allow`. A file with `allow = true` and `http = false` came from a stdio
    /// user, whose access is switched off once instead of opening a port by surprise.
    pub http: bool,
    /// The HTTP port, chosen once at first enable from 49152-65535 and never changed silently.
    /// `0` means none has been chosen yet.
    pub http_port: u16,
}

/// MCP confirmation policy. A missing or unknown value means `Control`, the cautious default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum McpConfirmation {
    /// Never ask.
    Never,
    /// Ask before calls that change something.
    #[default]
    Control,
    /// Ask before every call, reads included.
    All,
}

/// A `confirmation` this version does not know is logged and read as `Control`, so one bad value
/// does not make the whole file fail to load.
fn lenient_confirmation<'de, D: Deserializer<'de>>(d: D) -> Result<McpConfirmation, D::Error> {
    let raw = toml::Value::deserialize(d)?;
    Ok(raw.try_into().unwrap_or_else(|e: toml::de::Error| {
        tracing::warn!(error = %e.message(), "[mcp] confirmation ignored: unknown value");
        McpConfirmation::Control
    }))
}

/// `[gamepad]`: game controller input (ADR-0022).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GamepadConfig {
    pub enabled: bool,
    /// Stick travel ignored around the centre, `0.05..=0.5`.
    pub deadzone: f32,
    /// PTZ speed at full stick, `0.1..=1.0`.
    pub ptz_speed: f32,
    pub invert_y: bool,
    /// Act while the window is not focused.
    pub background: bool,
    /// Remapped buttons only: action name -> button name.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub bindings: BTreeMap<String, String>,
}

impl Default for GamepadConfig {
    fn default() -> Self {
        GamepadConfig {
            enabled: true,
            deadzone: 0.2,
            ptz_speed: 0.6,
            invert_y: false,
            background: false,
            bindings: BTreeMap::new(),
        }
    }
}

/// `[shortcuts]`: keyboard shortcuts of the main window (action registry, 2026-12-06 spec).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShortcutsConfig {
    /// Actions pinned to every camera's hover bar, by action id, in pin order. `None` (left out
    /// of the file) means the default pins; an empty list means the user unpinned everything.
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "lenient_pinned"
    )]
    pub pinned: Option<Vec<String>>,
    /// Changed actions only: action id -> chords such as `"Ctrl+Comma"`. An empty list means
    /// the user unbound the action.
    #[serde(
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "lenient_bindings"
    )]
    pub bindings: BTreeMap<String, Vec<String>>,
    /// `true` turns the single-key shortcuts off (a letter or digit with no Ctrl or Alt): they
    /// are on by default (owner D8, UX-35).
    #[serde(skip_serializing_if = "is_false")]
    pub single_keys_off: bool,
}

/// `serde` helper: leave a `false` flag out of the file.
fn is_false(v: &bool) -> bool {
    !*v
}

/// A `shortcuts` value of the wrong type (a hand-edited file) means no overrides, not a config
/// that fails to load.
fn lenient_shortcuts<'de, D: Deserializer<'de>>(d: D) -> Result<ShortcutsConfig, D::Error> {
    let raw = toml::Value::deserialize(d)?;
    Ok(raw.try_into().unwrap_or_else(|e: toml::de::Error| {
        tracing::warn!(error = %e.message(), "[shortcuts] ignored: invalid value");
        ShortcutsConfig::default()
    }))
}

/// `bindings` that is not a table is ignored; an entry that is not a list of strings is dropped
/// and the others stay.
fn lenient_bindings<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<BTreeMap<String, Vec<String>>, D::Error> {
    let toml::Value::Table(raw) = toml::Value::deserialize(d)? else {
        tracing::warn!("[shortcuts] bindings ignored: not a table");
        return Ok(BTreeMap::new());
    };
    Ok(raw
        .into_iter()
        .filter_map(|(id, v)| match v.try_into::<Vec<String>>() {
            Ok(chords) => Some((id, chords)),
            Err(_) => {
                tracing::warn!(action = %id, "shortcut ignored: not a list of strings");
                None
            }
        })
        .collect())
}

/// `pinned` that is not a list means the default pins; an entry that is not a string is dropped
/// and the others stay.
fn lenient_pinned<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Vec<String>>, D::Error> {
    let toml::Value::Array(raw) = toml::Value::deserialize(d)? else {
        tracing::warn!("[shortcuts] pinned ignored: not a list");
        return Ok(None);
    };
    Ok(Some(
        raw.into_iter()
            .filter_map(|v| match v {
                toml::Value::String(id) => Some(id),
                _ => {
                    tracing::warn!("pinned action ignored: not a string");
                    None
                }
            })
            .collect(),
    ))
}

impl ShortcutsConfig {
    /// No overrides: the table is left out of `config.toml`.
    pub fn is_empty(&self) -> bool {
        self.bindings.is_empty() && self.pinned.is_none() && !self.single_keys_off
    }
}

/// `[detection]`: local motion and object detection (ADR-0025). Off by default.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DetectionConfig {
    /// Master switch: no camera is analysed while this is off.
    pub enabled: bool,
    /// Legacy switch from before `device` (ADR-0030). Never acted on; kept so that files which
    /// hold the key still load without an "unknown key" notice.
    pub gpu: bool,
    /// Where the object model runs (ADR-0030).
    pub device: DetectDevice,
    /// How many cameras are analysed at once, within [`DetectionConfig::MAX_CAMERAS`].
    pub max_cameras: u8,
    /// Frames analysed per second per camera, within [`DetectionConfig::FPS`]. The Settings
    /// page offers the three [`DetectSpeed`] pairs; other values (a hand-edited file) are kept
    /// and shown as custom.
    pub fps: f32,
    /// Frames analysed per second across all cameras, within [`DetectionConfig::BUDGET_FPS`].
    pub budget_fps: f32,
    /// Motion sensitivity, `0.0..=1.0` (higher finds smaller changes).
    pub motion_sensitivity: f32,
    /// Draw a coloured border around a tile while something is detected.
    pub highlight_border: bool,
    /// Add local detections to the notification centre (throttled).
    pub notify: bool,
    /// Per-camera mode and classes: `device_id -> settings`. Absent means off.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub cameras: BTreeMap<String, CameraDetection>,
    /// Follow people across cameras and learn walking times (ADR-0064). Fresh installs turn this
    /// on; turning it off wipes every track, zone, transit time and appearance histogram in RAM.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub story_tracking: bool,
    /// Show the cross-camera tracking story as a live notification (ADR-0064, O4). Off by
    /// default and without effect unless `story_tracking` is on; the story text is never
    /// written to the alarm history either way.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub story_alerts: bool,
    /// Let the tracking story break ties with a colour histogram of the person's box. Off by
    /// default; fresh installs turn it on; the histogram stays in RAM for at most 10 minutes.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub story_appearance: bool,
}

impl Default for DetectionConfig {
    fn default() -> Self {
        DetectionConfig {
            enabled: false,
            gpu: false,
            device: DetectDevice::default(),
            max_cameras: 4,
            fps: DetectSpeed::Balanced.fps(),
            budget_fps: DetectSpeed::Balanced.budget_fps(),
            motion_sensitivity: 0.5,
            highlight_border: true,
            notify: false,
            cameras: BTreeMap::new(),
            story_tracking: false,
            story_alerts: false,
            story_appearance: false,
        }
    }
}

impl DetectionConfig {
    /// Cameras analysed at once: what the Settings slider offers and the worker clamps to.
    pub const MAX_CAMERAS: std::ops::RangeInclusive<u8> = 1..=16;
    /// Frames analysed per second per camera, as the worker clamps it.
    pub const FPS: std::ops::RangeInclusive<f32> = 1.0..=15.0;
    /// Frames analysed per second across all cameras, as the worker clamps it.
    pub const BUDGET_FPS: std::ops::RangeInclusive<f32> = 1.0..=40.0;

    /// The speed preset whose `fps` and `budget_fps` equal this config's, `None` for any other
    /// (custom) pair.
    pub fn speed(&self) -> Option<DetectSpeed> {
        DetectSpeed::ALL
            .into_iter()
            .find(|s| s.fps() == self.fps && s.budget_fps() == self.budget_fps)
    }

    /// Stores the `fps` and `budget_fps` of `speed`.
    pub fn set_speed(&mut self, speed: DetectSpeed) {
        self.fps = speed.fps();
        self.budget_fps = speed.budget_fps();
    }

    /// The settings detection really runs with. With `eco` on the speed is capped at the
    /// [`DetectSpeed::Saver`] pair (a slower hand-edited value stays), so detection keeps
    /// running at the least cost. The saved config is never changed: turning Eco off brings
    /// the chosen speed back.
    pub fn effective(&self, eco: bool) -> std::borrow::Cow<'_, DetectionConfig> {
        let (fps, budget) = (DetectSpeed::Saver.fps(), DetectSpeed::Saver.budget_fps());
        if !eco || (self.fps <= fps && self.budget_fps <= budget) {
            return std::borrow::Cow::Borrowed(self);
        }
        let mut capped = self.clone();
        capped.fps = capped.fps.min(fps);
        capped.budget_fps = capped.budget_fps.min(budget);
        std::borrow::Cow::Owned(capped)
    }

    /// The device the model really loads on. Auto means the CPU while `eco` is on: the Windows ML
    /// engine costs about 300 MB of working set on top of the CPU model (ADR-0034), and the Saver
    /// speed Eco caps detection at leaves the CPU plenty of time. A device the user picked on
    /// purpose (Gpu or Cpu) is kept. The saved config is never changed.
    pub fn device_for(&self, eco: bool) -> DetectDevice {
        match self.device {
            DetectDevice::Auto if eco => DetectDevice::Cpu,
            device => device,
        }
    }

    /// The settings for one camera; off when none are saved.
    pub fn camera(&self, id: &DeviceId) -> CameraDetection {
        self.cameras.get(id.as_str()).copied().unwrap_or_default()
    }

    /// Stores `cam` for `id`; an all-default entry is removed so the file stays small.
    pub fn set_camera(&mut self, id: &DeviceId, cam: CameraDetection) {
        if cam == CameraDetection::default() {
            self.cameras.remove(id.as_str());
        } else {
            self.cameras.insert(id.as_str().to_owned(), cam);
        }
    }
}

/// How often local detection looks at a camera: a named pair of `fps` and `budget_fps`. It is
/// not stored itself; the two numbers are (ADR-0025), so older files keep loading unchanged.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DetectSpeed {
    /// 2 frames per second per camera, 8 in total: the least work.
    Saver,
    /// 5 per camera, 15 in total: the default.
    Balanced,
    /// 10 per camera, 30 in total: boxes follow moving objects closely, at a higher cost.
    Realtime,
}

impl DetectSpeed {
    /// In the order the Settings page lists them.
    pub const ALL: [DetectSpeed; 3] = [
        DetectSpeed::Saver,
        DetectSpeed::Balanced,
        DetectSpeed::Realtime,
    ];

    /// Frames analysed per second per camera.
    pub fn fps(self) -> f32 {
        match self {
            DetectSpeed::Saver => 2.0,
            DetectSpeed::Balanced => 5.0,
            DetectSpeed::Realtime => 10.0,
        }
    }

    /// Frames analysed per second across all cameras.
    pub fn budget_fps(self) -> f32 {
        match self {
            DetectSpeed::Saver => 8.0,
            DetectSpeed::Balanced => 15.0,
            DetectSpeed::Realtime => 30.0,
        }
    }
}

/// Where the object model runs (ADR-0030).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DetectDevice {
    /// The GPU when it loads the model and passes a self-check, otherwise the CPU.
    #[default]
    Auto,
    /// The GPU whenever it loads the model, without the accuracy self-check; the CPU if not.
    Gpu,
    /// Always the CPU.
    Cpu,
}

/// What to look for on one camera.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DetectMode {
    #[default]
    Off,
    Motion,
    Objects,
}

/// One camera's detection settings. Class switches apply to [`DetectMode::Objects`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CameraDetection {
    pub mode: DetectMode,
    pub person: bool,
    pub vehicle: bool,
    pub animal: bool,
}

impl Default for CameraDetection {
    fn default() -> Self {
        CameraDetection {
            mode: DetectMode::Off,
            person: true,
            vehicle: true,
            animal: true,
        }
    }
}

/// Preferred UI language (`"system"`, `"vi"`, `"en"`). Missing key defaults to `System`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LanguagePref {
    #[default]
    System,
    Vi,
    En,
}

/// Preferred colour theme (`"system"`, `"light"`, `"dark"`). Missing key defaults to `System`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemePref {
    #[default]
    System,
    Light,
    Dark,
}

/// User-selected accent colour (`"blue"`, `"teal"`, `"green"`, `"amber"`, `"rose"`, `"violet"`,
/// `"graphite"`, `"windows"`). Missing key defaults to `Blue`; an unknown value (for example a
/// preset added by a newer build) or a value that is not a string also falls back to `Blue`
/// instead of failing the whole config.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AccentPref {
    #[default]
    Blue,
    Teal,
    Green,
    Amber,
    Rose,
    Violet,
    Graphite,
    /// Follow the Windows accent colour (falls back to blue when it cannot be read).
    Windows,
}

impl AccentPref {
    /// Every choice in the order the Settings swatches show them.
    pub const ALL: [AccentPref; 8] = [
        AccentPref::Blue,
        AccentPref::Teal,
        AccentPref::Green,
        AccentPref::Amber,
        AccentPref::Rose,
        AccentPref::Violet,
        AccentPref::Graphite,
        AccentPref::Windows,
    ];

    fn from_token(token: &str) -> Self {
        match token {
            "teal" => Self::Teal,
            "green" => Self::Green,
            "amber" => Self::Amber,
            "rose" => Self::Rose,
            "violet" => Self::Violet,
            "graphite" => Self::Graphite,
            "windows" => Self::Windows,
            _ => Self::Blue,
        }
    }
}

impl<'de> Deserialize<'de> for AccentPref {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // Any value that is not a known token, a number or a table included, falls back to Blue.
        Ok(match toml::Value::deserialize(deserializer)? {
            toml::Value::String(token) => Self::from_token(&token),
            _ => Self::Blue,
        })
    }
}

/// How the camera sidebar shows its cameras: compact rows (`"list"`, the default) or cards
/// with a preview (`"cards"`, ADR-0058). An unknown value or a value that is not a string falls
/// back to `List` instead of failing the whole config.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ListMode {
    #[default]
    List,
    Cards,
}

impl<'de> Deserialize<'de> for ListMode {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(match toml::Value::deserialize(deserializer)? {
            toml::Value::String(token) if token == "cards" => Self::Cards,
            _ => Self::List,
        })
    }
}

/// How PTZ preset pickers display saved positions: thumbnail cards (`"cards"`, the default,
/// ADR-0056), compact rows (`"list"`), or a structured table (`"table"`). An unknown value or a
/// value that is not a string falls back to `Cards` instead of failing the whole config.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PresetViewMode {
    #[default]
    Cards,
    List,
    Table,
}

impl<'de> Deserialize<'de> for PresetViewMode {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(match toml::Value::deserialize(deserializer)? {
            toml::Value::String(token) if token == "list" => Self::List,
            toml::Value::String(token) if token == "table" => Self::Table,
            _ => Self::Cards,
        })
    }
}

/// `[ui]` appearance preferences.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiConfig {
    pub language: LanguagePref,
    pub theme: ThemePref,
    /// Accent colour used for selection, focus, toggles and primary buttons.
    pub accent: AccentPref,
    /// When `true`, keep the native Windows title bar instead of CamDeck's frameless header bar.
    pub system_title_bar: bool,
    /// Strict mode: floating popups stay above every window. Off by default, which raises a
    /// popup above other windows only when it opens (ADR-0026).
    pub popups_on_top: bool,
    /// When `true`, closing the window hides Peeper to the Windows notification area (tray)
    /// instead of quitting, so detection, schedules and MCP keep running. Default `false`.
    pub close_to_tray: bool,
    /// When `true` and Windows start-up is enabled, launch Peeper minimised to the tray
    /// (`--minimized`). Default `false`.
    pub start_minimized: bool,
    /// How the camera sidebar shows its cameras: rows or cards with a preview (ADR-0058).
    pub list_mode: ListMode,
    /// How PTZ preset pickers show saved positions: thumbnail cards, compact list, or table.
    pub preset_view_mode: PresetViewMode,
    /// Motion preference: `false` follows the Windows "Show animations" setting, `true` always
    /// reduces motion (no fades or slides).
    pub reduce_motion: bool,
}

fn default_rtsp_port() -> u16 {
    554
}

fn default_onvif_port() -> u16 {
    80
}

/// One `[[camera]]` entry. `needs_secret` marks a camera saved without a secret
/// ("needs password"), e.g. after a Studio import or when the secret store was unavailable.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CameraConfig {
    pub id: DeviceId,
    pub name: String,
    pub provider: ProviderId,
    pub preset: PresetKey,
    pub host: String,
    #[serde(default = "default_rtsp_port")]
    pub rtsp_port: u16,
    #[serde(default = "default_onvif_port")]
    pub onvif_port: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub main_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub_path: Option<String>,
    #[serde(default)]
    pub needs_secret: bool,
    /// The room or group the camera list files it under ("Trong nhà", "Ngoài trời"). Empty
    /// means no group: the camera is listed without a header. Older files have no key.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub group: String,
}

impl CameraConfig {
    /// A camera with default ports and no optional fields set.
    pub fn new(
        id: DeviceId,
        name: impl Into<String>,
        provider: ProviderId,
        preset: PresetKey,
        host: impl Into<String>,
    ) -> Self {
        CameraConfig {
            id,
            name: name.into(),
            provider,
            preset,
            host: host.into(),
            rtsp_port: default_rtsp_port(),
            onvif_port: default_onvif_port(),
            username: None,
            main_path: None,
            sub_path: None,
            needs_secret: false,
            group: String::new(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "MediaConfigDisk", into = "MediaConfigDisk")]
pub struct MediaConfig {
    /// In memory `Auto | Gpu | Cpu`. On disk `Gpu` is `decode = "auto"` plus
    /// `decode_force_gpu = true`, so an older build (which knows only `auto` and `cpu`)
    /// still reads the file (see [`MediaConfigDisk`]).
    pub decode: DecodeMode,
    /// The GPU that decodes (and `Auto`/`Gpu` use): a stable id from `camdeck-media`'s
    /// `adapter_id`. `None` = the system default (the first hardware adapter). Absent in
    /// older files: `None`.
    pub decode_adapter: Option<String>,
    /// Half duplex: mute the talking tile's live audio while talk is on (ADR-0017). Default
    /// `false`: the talking tile plays its live audio (full duplex, ADR-0054).
    pub mute_live_while_talking: bool,
    /// Sharper digital zoom (ADR-0053). Absent in older files: `Auto`.
    pub sharper_zoom: SharperZoom,
}

/// The `[media]` table as written to `config.toml`. A build that predates `DecodeMode::Gpu`
/// fails on `decode = "gpu"` and would treat the whole file as corrupt, so the file keeps
/// `decode` at `auto` or `cpu` and stores GPU mode as `decode = "auto"` with
/// `decode_force_gpu = true`. Older builds only warn about the unknown keys. On read,
/// `decode = "cpu"` wins over the flag; `decode = "gpu"` is still accepted but never written.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct MediaConfigDisk {
    decode: DecodeMode,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    decode_force_gpu: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    decode_adapter: Option<String>,
    mute_live_while_talking: bool,
    sharper_zoom: SharperZoom,
}

impl From<MediaConfigDisk> for MediaConfig {
    fn from(d: MediaConfigDisk) -> Self {
        let decode = match d.decode {
            DecodeMode::Auto if d.decode_force_gpu => DecodeMode::Gpu,
            mode => mode,
        };
        Self {
            decode,
            decode_adapter: d.decode_adapter,
            mute_live_while_talking: d.mute_live_while_talking,
            sharper_zoom: d.sharper_zoom,
        }
    }
}

impl From<MediaConfig> for MediaConfigDisk {
    fn from(m: MediaConfig) -> Self {
        let (decode, decode_force_gpu) = match m.decode {
            DecodeMode::Gpu => (DecodeMode::Auto, true),
            mode => (mode, false),
        };
        Self {
            decode,
            decode_force_gpu,
            decode_adapter: m.decode_adapter,
            mute_live_while_talking: m.mute_live_while_talking,
            sharper_zoom: m.sharper_zoom,
        }
    }
}

/// Sharper digital zoom (ADR-0053): crop-aware decode, a sharper scaler for the focused
/// zoomed tile and a sharpening pass when the picture is drawn. `Off` draws today's bilinear.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SharperZoom {
    #[default]
    Auto,
    Off,
}

/// `dir = None` means `<DataDir>\snapshots`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SnapshotConfig {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dir: Option<PathBuf>,
}

/// `dir = None` means the snapshot folder.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RecordingConfig {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dir: Option<PathBuf>,
    /// The last folder a clip was exported to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clip_dir: Option<PathBuf>,
}

/// Notification configuration for OS toasts and alarms.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NotificationConfig {
    /// Whether notifications are globally enabled. Defaults to true.
    pub enabled: bool,
    /// Per-camera toggle: camera id -> enabled (defaults to true if missing).
    pub cameras: BTreeMap<String, bool>,
    /// Legacy allow-list for the first five kinds (motion, person, vehicle,
    /// sound, doorbell). A legacy kind missing here is off. Kept so old config
    /// files keep their choices; see [`NotificationConfig::kind_enabled`].
    pub kinds: Vec<String>,
    /// Kinds the user turned off. Any kind not listed is on, so kinds added
    /// later (and unknown vendor codes, filed under `other`) notify by default.
    pub off_kinds: Vec<String>,
    /// Optional Do Not Disturb schedule (start hour/min, end hour/min, 24-hour local time).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dnd: Option<DndSchedule>,
    /// What to show for events that happened while Peeper was closed or the PC was asleep.
    pub at_startup: StartupNotify,
}

/// Behaviour for events missed while Peeper was closed or the PC was asleep (ADR-0076).
///
/// An event is *old* when it is stamped before Peeper started; old events never
/// toast one by one. A *missed* event is an old event stamped after the last-seen
/// marker (`DataDir::notify_seen`) that would otherwise have toasted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StartupNotify {
    /// One toast "N events while Peeper was closed" or "... the PC was asleep"; none if 0.
    #[default]
    Summary,
    /// No summary toast at all, at start-up or after a sleep.
    Nothing,
}

impl Default for NotificationConfig {
    fn default() -> Self {
        NotificationConfig {
            enabled: true,
            cameras: BTreeMap::new(),
            kinds: vec![
                "motion".into(),
                "person".into(),
                "vehicle".into(),
                "sound".into(),
                "doorbell".into(),
            ],
            // EZVIZ does not push "back online" by default; neither do we.
            off_kinds: vec!["online".into()],
            dnd: None,
            at_startup: StartupNotify::Summary,
        }
    }
}

/// The kinds the legacy `kinds` allow-list governs.
const LEGACY_KINDS: [&str; 5] = ["motion", "person", "vehicle", "sound", "doorbell"];

impl NotificationConfig {
    /// Whether alarms of `kind` (an `EventKind` string, or `other`) notify.
    pub fn kind_enabled(&self, kind: &str) -> bool {
        if self.off_kinds.iter().any(|k| k == kind) {
            return false;
        }
        !LEGACY_KINDS.contains(&kind) || self.kinds.iter().any(|k| k == kind)
    }

    /// Turn notifications for `kind` on or off, keeping both lists in step.
    pub fn set_kind_enabled(&mut self, kind: &str, on: bool) {
        self.off_kinds.retain(|k| k != kind);
        if !on {
            self.off_kinds.push(kind.to_string());
        }
        if LEGACY_KINDS.contains(&kind) {
            self.kinds.retain(|k| k != kind);
            if on {
                self.kinds.push(kind.to_string());
            }
        }
    }
}

/// Do Not Disturb time range in 24-hour local time.
///
/// Can cross midnight (e.g. 22:00 to 07:00).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DndSchedule {
    pub start: (u8, u8),
    pub end: (u8, u8),
}

impl DndSchedule {
    pub fn is_active_at(&self, hour: u8, minute: u8) -> bool {
        let current = hour as u16 * 60 + minute as u16;
        let start = self.start.0 as u16 * 60 + self.start.1 as u16;
        let end = self.end.0 as u16 * 60 + self.end.1 as u16;
        if start <= end {
            current >= start && current < end
        } else {
            // Wraps past midnight (e.g. 22:00 to 07:00)
            current >= start || current < end
        }
    }
}

/// Day of the week for a scheduled PTZ preset, in local time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Weekday {
    Mon,
    Tue,
    Wed,
    Thu,
    Fri,
    Sat,
    Sun,
}

impl Weekday {
    /// Monday through Sunday in display order.
    pub const ALL: [Weekday; 7] = [
        Weekday::Mon,
        Weekday::Tue,
        Weekday::Wed,
        Weekday::Thu,
        Weekday::Fri,
        Weekday::Sat,
        Weekday::Sun,
    ];

    /// Converts a `time::Weekday` into a config [`Weekday`].
    pub fn from_time(day: time::Weekday) -> Self {
        match day {
            time::Weekday::Monday => Weekday::Mon,
            time::Weekday::Tuesday => Weekday::Tue,
            time::Weekday::Wednesday => Weekday::Wed,
            time::Weekday::Thursday => Weekday::Thu,
            time::Weekday::Friday => Weekday::Fri,
            time::Weekday::Saturday => Weekday::Sat,
            time::Weekday::Sunday => Weekday::Sun,
        }
    }
}

fn default_true() -> bool {
    true
}

fn default_all_days() -> Vec<Weekday> {
    Weekday::ALL.to_vec()
}

fn default_preset_number() -> u16 {
    1
}

/// Local wall-clock time (`HH:MM`, 24-hour, `00:00`..=`23:59`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ScheduleTime {
    pub hour: u8,
    pub minute: u8,
}

impl ScheduleTime {
    pub fn new(hour: u8, minute: u8) -> Option<Self> {
        (hour < 24 && minute < 60).then_some(ScheduleTime { hour, minute })
    }

    /// Strict `"HH:MM"` parser used by TOML deserialisation (`00:00`..=`23:59`).
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim();
        let (h, m) = s.split_once(':')?;
        if h.len() != 2
            || m.len() != 2
            || !h.bytes().all(|b| b.is_ascii_digit())
            || !m.bytes().all(|b| b.is_ascii_digit())
        {
            return None;
        }
        let hour = h.parse::<u8>().ok()?;
        let minute = m.parse::<u8>().ok()?;
        Self::new(hour, minute)
    }

    /// Relaxed `"H:MM"` or `"HH:MM"` parser for user text input in the schedule editor.
    pub fn parse_input(s: &str) -> Option<Self> {
        let s = s.trim();
        let (h, m) = s.split_once(':')?;
        if !(1..=2).contains(&h.len())
            || m.len() != 2
            || !h.bytes().all(|b| b.is_ascii_digit())
            || !m.bytes().all(|b| b.is_ascii_digit())
        {
            return None;
        }
        let hour = h.parse::<u8>().ok()?;
        let minute = m.parse::<u8>().ok()?;
        Self::new(hour, minute)
    }

    pub fn minutes_since_midnight(self) -> u16 {
        u16::from(self.hour) * 60 + u16::from(self.minute)
    }
}

impl std::fmt::Display for ScheduleTime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:02}:{:02}", self.hour, self.minute)
    }
}

impl Serialize for ScheduleTime {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for ScheduleTime {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(d)?;
        ScheduleTime::parse(&raw).ok_or_else(|| {
            serde::de::Error::custom(format!("time must be HH:MM (00:00..=23:59), got {raw:?}"))
        })
    }
}

/// One scheduled PTZ preset rule for a camera.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PresetScheduleEntry {
    pub time: ScheduleTime,
    /// Local days of the week on which this entry fires. Defaults to every day.
    #[serde(default = "default_all_days")]
    pub days: Vec<Weekday>,
    /// 1-based preset number (e.g. `1`, `2`, `3`).
    #[serde(default = "default_preset_number")]
    pub preset: u16,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

impl Default for PresetScheduleEntry {
    fn default() -> Self {
        PresetScheduleEntry {
            time: ScheduleTime { hour: 7, minute: 0 },
            days: default_all_days(),
            preset: default_preset_number(),
            enabled: true,
        }
    }
}

/// Per-camera preset schedule: a master enable flag and ordered schedule entries.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CameraPresetSchedule {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default, deserialize_with = "lenient_entries")]
    pub entries: Vec<PresetScheduleEntry>,
}

/// Deserializes each item on its own: an item that does not parse is dropped with a warning,
/// so one hand-edited bad value never costs the user the rest of `config.toml`.
fn lenient_items<'de, D, T>(d: D, what: &str) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: serde::de::DeserializeOwned,
{
    let raw = Vec::<toml::Value>::deserialize(d)?;
    Ok(raw
        .into_iter()
        .enumerate()
        .filter_map(|(i, v)| match v.try_into::<T>() {
            Ok(item) => Some(item),
            Err(e) => {
                tracing::warn!(index = i, error = %e.message(), "{what} ignored: invalid value");
                None
            }
        })
        .collect())
}

fn lenient_entries<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<PresetScheduleEntry>, D::Error> {
    lenient_items(d, "preset schedule entry")
}

fn lenient_schedules<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<BTreeMap<String, CameraPresetSchedule>, D::Error> {
    let raw = BTreeMap::<String, toml::Value>::deserialize(d)?;
    Ok(raw
        .into_iter()
        .filter_map(|(id, v)| match v.try_into::<CameraPresetSchedule>() {
            Ok(sched) => Some((id, sched)),
            Err(e) => {
                tracing::warn!(error = %e.message(), "preset schedule ignored: invalid value");
                None
            }
        })
        .collect())
}

/// A detection area saved for one PTZ preset: the wire form of a
/// [`camdeck_core::area::DetectionArea`] (`cells` is `rows * cols` characters of `0` / `1`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresetArea {
    /// `motion` or `human`.
    #[serde(default = "motion_kind")]
    pub kind: String,
    pub rows: u8,
    pub cols: u8,
    pub cells: String,
}

fn motion_kind() -> String {
    DetectionZone::Motion.as_str().to_owned()
}

impl PresetArea {
    #[must_use]
    pub fn from_area(area: &DetectionArea) -> Self {
        PresetArea {
            kind: area.zone().as_str().to_owned(),
            rows: area.rows(),
            cols: area.cols(),
            cells: area.cells_string(),
        }
    }

    /// The area, or `None` when the entry is invalid.
    #[must_use]
    pub fn to_area(&self) -> Option<DetectionArea> {
        let zone = DetectionZone::from_wire(&self.kind)?;
        DetectionArea::from_cells(zone, self.rows, self.cols, &self.cells).ok()
    }
}

fn lenient_preset_areas<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<BTreeMap<String, BTreeMap<String, PresetArea>>, D::Error> {
    let raw = BTreeMap::<String, toml::Value>::deserialize(d)?;
    let mut out = BTreeMap::new();
    // The device key can hold a camera serial, so the log names the camera by its position.
    for (camera, (device, v)) in raw.into_iter().enumerate() {
        let Ok(presets) = v.try_into::<BTreeMap<String, toml::Value>>() else {
            tracing::warn!(camera, "preset detection areas ignored: invalid value");
            continue;
        };
        let areas: BTreeMap<String, PresetArea> = presets
            .into_iter()
            .filter_map(|(preset, v)| match v.try_into::<PresetArea>() {
                Ok(a) if a.to_area().is_some() => Some((preset, a)),
                Ok(_) => {
                    tracing::warn!(camera, preset = %preset, "preset detection area ignored: invalid grid");
                    None
                }
                Err(e) => {
                    tracing::warn!(camera, preset = %preset, error = %e.message(), "preset detection area ignored: invalid value");
                    None
                }
            })
            .collect();
        if !areas.is_empty() {
            out.insert(device, areas);
        }
    }
    Ok(out)
}

fn lenient_areas<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Area>, D::Error> {
    let raw = toml::Value::deserialize(d)?;
    let Some(items) = raw.as_array() else {
        tracing::warn!("camera areas ignored: expected an array");
        return Ok(Vec::new());
    };
    let mut parsed = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        // Area camera lists can contain bridge device ids with serials, so log only the index.
        match item.clone().try_into::<Area>() {
            Ok(area) => parsed.push(area),
            Err(e) => {
                tracing::warn!(index, error = %e.message(), "camera area ignored: invalid value");
            }
        }
    }
    Ok(sanitize_areas(parsed))
}

fn lenient_map_cameras<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<BTreeMap<String, MapPoint>, D::Error> {
    let raw = toml::Value::deserialize(d)?;
    let Some(table) = raw.as_table() else {
        tracing::warn!("map_cameras ignored: expected a table");
        return Ok(BTreeMap::new());
    };
    let mut out = BTreeMap::new();
    for (index, (key, value)) in table.iter().enumerate() {
        let trimmed = key.trim();
        if trimmed.is_empty() {
            continue;
        }
        // Device ids can contain vendor serials, so log only the numeric entry index.
        match value.clone().try_into::<MapPoint>() {
            Ok(point) => {
                if let Some(clean) = point.sanitize() {
                    out.insert(trimmed.to_owned(), clean);
                } else {
                    tracing::warn!(index, "map camera position ignored: non-finite coordinates");
                }
            }
            Err(e) => {
                tracing::warn!(index, error = %e.message(), "map camera position ignored: invalid value");
            }
        }
    }
    Ok(out)
}

impl Default for CameraPresetSchedule {
    fn default() -> Self {
        CameraPresetSchedule {
            enabled: true,
            entries: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BridgeConfig {
    pub enabled: bool,
    pub accounts: Vec<AccountMeta>,
}

/// Account metadata only; refs are secret-store keys, never secrets.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountMeta {
    pub account_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(default)]
    pub credential_refs: Vec<String>,
}

/// Saved outer position and inner size (in logical points) of one floating popup window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PopupRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// `<DataDir>\layout.toml`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Layout {
    #[serde(default = "current_version")]
    pub version: u32,
    pub grid: Grid,
    /// Page → tile → device. TOML has no null, so an empty slot is written as `""`.
    #[serde(with = "pages_serde")]
    pub pages: Vec<Vec<Option<DeviceId>>>,
    /// `(page, tile)` of the fullscreen tile.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fullscreen: Option<(usize, usize)>,
    /// Remembered position and size per floating popup kind (e.g. `"settings"`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub popups: BTreeMap<String, PopupRect>,
}

impl Default for Layout {
    fn default() -> Self {
        let grid = Grid::default();
        Layout {
            version: CURRENT,
            grid,
            pages: vec![vec![None; grid.tiles()]],
            fullscreen: None,
            popups: BTreeMap::new(),
        }
    }
}

/// Tiles per page; written as the tile count (`grid = 4`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Grid {
    G1,
    #[default]
    G4,
    G9,
    G16,
}

impl Grid {
    pub fn tiles(self) -> usize {
        match self {
            Grid::G1 => 1,
            Grid::G4 => 4,
            Grid::G9 => 9,
            Grid::G16 => 16,
        }
    }
}

impl Serialize for Grid {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_u8(self.tiles() as u8)
    }
}

impl<'de> Deserialize<'de> for Grid {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        match u8::deserialize(d)? {
            1 => Ok(Grid::G1),
            4 => Ok(Grid::G4),
            9 => Ok(Grid::G9),
            16 => Ok(Grid::G16),
            n => Err(serde::de::Error::custom(format!(
                "grid must be 1, 4, 9 or 16, got {n}"
            ))),
        }
    }
}

mod pages_serde {
    use super::*;

    pub fn serialize<S: Serializer>(
        pages: &[Vec<Option<DeviceId>>],
        s: S,
    ) -> Result<S::Ok, S::Error> {
        let flat: Vec<Vec<&str>> = pages
            .iter()
            .map(|p| {
                p.iter()
                    .map(|t| t.as_ref().map_or("", |d| d.as_str()))
                    .collect()
            })
            .collect();
        flat.serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        d: D,
    ) -> Result<Vec<Vec<Option<DeviceId>>>, D::Error> {
        let flat = Vec::<Vec<String>>::deserialize(d)?;
        Ok(flat
            .into_iter()
            .map(|p| {
                p.into_iter()
                    .map(|t| (!t.is_empty()).then(|| DeviceId::from(t)))
                    .collect()
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(v: &toml::Value, out: &mut Vec<String>) {
        match v {
            toml::Value::Table(t) => {
                for (k, v) in t {
                    out.push(k.clone());
                    keys(v, out);
                }
            }
            toml::Value::Array(a) => a.iter().for_each(|v| keys(v, out)),
            _ => {}
        }
    }

    #[test]
    fn a_camera_from_before_groups_loads_ungrouped_and_a_group_round_trips() {
        // A `[[camera]]` entry written before `group` existed.
        let old = r#"
version = 1

[[camera]]
id = "lan:cam-1"
name = "Gate"
provider = "lan"
preset = "generic"
host = "192.0.2.10"
"#;
        let c: Config = toml::from_str(old).unwrap();
        assert_eq!(c.camera.len(), 1);
        assert_eq!(c.camera[0].group, "");
        // No group: no key is written, so the file stays as it was.
        let text = toml::to_string(&c).unwrap();
        assert!(!text.contains("group"), "{text}");

        let mut c = c;
        c.camera[0].group = "Ngoài trời".into();
        let text = toml::to_string(&c).unwrap();
        assert!(text.contains("group = \"Ngoài trời\""), "{text}");
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(back.camera[0].group, "Ngoài trời");
        assert_eq!(back, c);
    }

    #[test]
    fn gamepad_defaults_when_missing_and_round_trips() {
        let c: Config = toml::from_str("version = 1\n").unwrap();
        assert_eq!(c.gamepad, GamepadConfig::default());
        assert!(c.gamepad.enabled && !c.gamepad.background && !c.gamepad.invert_y);

        let mut c = Config::default();
        c.gamepad.deadzone = 0.3;
        c.gamepad.invert_y = true;
        c.gamepad.bindings.insert("snapshot".into(), "north".into());
        let back: Config = toml::from_str(&toml::to_string(&c).unwrap()).unwrap();
        assert_eq!(back.gamepad, c.gamepad);
    }

    #[test]
    fn shortcuts_default_when_missing_and_round_trip() {
        // A config written before `[shortcuts]` existed loads with no overrides.
        let c: Config = toml::from_str(
            "version = 1
[gamepad]
enabled = false
",
        )
        .unwrap();
        assert_eq!(c.shortcuts, ShortcutsConfig::default());
        assert!(!toml::to_string(&c).unwrap().contains("[shortcuts]"));

        let mut c = Config::default();
        c.shortcuts
            .bindings
            .insert("camera.snapshot".into(), vec!["Ctrl+S".into()]);
        c.shortcuts.bindings.insert("camera.mute".into(), vec![]);
        let text = toml::to_string(&c).unwrap();
        assert!(text.contains("[shortcuts"), "{text}");
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(back.shortcuts, c.shortcuts);
    }

    #[test]
    fn a_shortcuts_table_of_the_wrong_type_loads_as_the_defaults() {
        for text in [
            "version = 1
shortcuts = 5
",
            "version = 1
shortcuts = [1, 2]
",
            "version = 1
[shortcuts]
bindings = \"x\"
",
            "version = 1
[shortcuts]
bindings = [1, 2]
",
        ] {
            let c: Config = toml::from_str(text).unwrap_or_else(|e| panic!("{text}: {e}"));
            assert_eq!(c.shortcuts, ShortcutsConfig::default(), "{text}");
        }
        // One bad entry is dropped; the good one stays.
        let c: Config = toml::from_str(
            "version = 1
[shortcuts.bindings]
\"camera.mute\" = 5
\"camera.snapshot\" = [\"Ctrl+S\"]
",
        )
        .unwrap();
        assert_eq!(c.shortcuts.bindings.len(), 1);
        assert_eq!(c.shortcuts.bindings["camera.snapshot"], vec!["Ctrl+S"]);
    }

    #[test]
    fn pinned_actions_round_trip_in_order_and_default_when_missing() {
        let c: Config = toml::from_str(
            "version = 1
",
        )
        .unwrap();
        assert_eq!(c.shortcuts.pinned, None);

        let mut c = Config::default();
        c.shortcuts.pinned = Some(vec!["camera.privacy".into(), "camera.mute".into()]);
        let text = toml::to_string(&c).unwrap();
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(back.shortcuts.pinned, c.shortcuts.pinned, "{text}");

        // Unpinning everything is kept, not read back as the defaults.
        c.shortcuts.pinned = Some(Vec::new());
        let back: Config = toml::from_str(&toml::to_string(&c).unwrap()).unwrap();
        assert_eq!(back.shortcuts.pinned, Some(Vec::new()));
    }

    #[test]
    fn a_pinned_list_of_the_wrong_type_loads_as_the_defaults() {
        let c: Config = toml::from_str(
            "version = 1
[shortcuts]
pinned = \"camera.mute\"
",
        )
        .unwrap();
        assert_eq!(c.shortcuts.pinned, None);
        let c: Config = toml::from_str(
            "version = 1
[shortcuts]
pinned = [5, \"camera.mute\"]
",
        )
        .unwrap();
        assert_eq!(c.shortcuts.pinned, Some(vec!["camera.mute".to_string()]));
    }

    #[test]
    fn single_key_shortcuts_are_on_by_default_and_the_off_switch_round_trips() {
        let c: Config = toml::from_str("version = 1\n").unwrap();
        assert!(!c.shortcuts.single_keys_off);

        let mut c = Config::default();
        c.shortcuts.single_keys_off = true;
        assert!(!c.shortcuts.is_empty());
        let text = toml::to_string(&c).unwrap();
        assert!(text.contains("single_keys_off = true"), "{text}");
        let back: Config = toml::from_str(&text).unwrap();
        assert!(back.shortcuts.single_keys_off, "{text}");

        // Back on: the key and the table leave the file again.
        c.shortcuts.single_keys_off = false;
        assert!(!toml::to_string(&c).unwrap().contains("single_keys_off"));
    }

    #[test]
    fn performance_defaults_to_eco_off_and_round_trips() {
        // A config written before `[performance]` existed loads with eco off.
        let c: Config = toml::from_str("version = 1\n").unwrap();
        assert_eq!(c.performance, PerformanceConfig::default());
        assert!(!c.performance.eco);

        let mut c = Config::default();
        c.performance.eco = true;
        let text = toml::to_string(&c).unwrap();
        assert!(text.contains("[performance]"), "{text}");
        let back: Config = toml::from_str(&text).unwrap();
        assert!(back.performance.eco);
    }

    #[test]
    fn mcp_access_is_off_by_default_and_round_trips() {
        let c: Config = toml::from_str("version = 1\n").unwrap();
        assert_eq!(c.mcp, McpConfig::default());
        assert!(!c.mcp.allow && !c.mcp.control, "agents are opt-in");
        assert_eq!(c.mcp.confirmation, McpConfirmation::Control);

        let mut c = Config::default();
        c.mcp.allow = true;
        c.mcp.confirmation = McpConfirmation::All;
        let text = toml::to_string(&c).unwrap();
        assert!(text.contains("[mcp]"), "{text}");
        let back: Config = toml::from_str(&text).unwrap();
        assert!(back.mcp.allow && !back.mcp.control);
        assert_eq!(back.mcp.confirmation, McpConfirmation::All);
        let never: McpConfig = toml::from_str("confirmation = \"never\"\n").unwrap();
        assert_eq!(never.confirmation, McpConfirmation::Never);
    }

    #[test]
    fn an_unknown_confirmation_value_falls_back_to_control_and_keeps_the_rest_of_the_file() {
        for bad in [
            "confirmation = \"sometimes\"",
            "confirmation = 3",
            "confirmation = [1]",
        ] {
            let text =
                format!("version = 1\n[performance]\neco = true\n[mcp]\nallow = true\n{bad}\n");
            let c: Config = toml::from_str(&text).unwrap();
            assert_eq!(c.mcp.confirmation, McpConfirmation::Control, "{bad}");
            assert!(
                c.mcp.allow && c.performance.eco,
                "the rest of the file stays: {bad}"
            );
        }
    }

    #[test]
    fn mcp_http_is_off_without_a_port_by_default_and_an_old_config_still_loads() {
        let old: Config =
            toml::from_str("version = 1\n[mcp]\nallow = true\ncontrol = true\n").unwrap();
        assert!(old.mcp.allow && old.mcp.control);
        assert!(!old.mcp.http, "HTTP is opt-in");
        assert_eq!(old.mcp.http_port, 0, "no port is chosen until first enable");

        let mut c = Config::default();
        c.mcp.allow = true;
        c.mcp.http = true;
        c.mcp.http_port = 51234;
        let text = toml::to_string(&c).unwrap();
        let back: Config = toml::from_str(&text).unwrap();
        assert!(back.mcp.http);
        assert_eq!(back.mcp.http_port, 51234);
        assert!(
            !text.to_lowercase().contains("token"),
            "the token never goes into config.toml: {text}"
        );
    }

    #[test]
    fn eco_caps_the_detection_speed_at_saver_without_changing_the_saved_one() {
        let mut d = DetectionConfig::default();
        d.set_speed(DetectSpeed::Realtime);
        // Off: the very same config is used.
        assert!(matches!(d.effective(false), std::borrow::Cow::Borrowed(_)));
        assert_eq!(d.effective(false).speed(), Some(DetectSpeed::Realtime));
        // On: Saver, whatever was chosen; everything else is kept.
        d.max_cameras = 6;
        d.motion_sensitivity = 0.8;
        let e = d.effective(true);
        assert_eq!(e.speed(), Some(DetectSpeed::Saver));
        assert_eq!((e.max_cameras, e.motion_sensitivity), (6, 0.8));
        assert_eq!(d.speed(), Some(DetectSpeed::Realtime), "saved value kept");
        d.set_speed(DetectSpeed::Balanced);
        assert_eq!(d.effective(true).speed(), Some(DetectSpeed::Saver));
        // A slower custom value is never raised, per field.
        d.fps = 1.0;
        d.budget_fps = 20.0;
        let e = d.effective(true);
        assert_eq!((e.fps, e.budget_fps), (1.0, 8.0));
        d.budget_fps = 4.0;
        assert!(matches!(d.effective(true), std::borrow::Cow::Borrowed(_)));
    }

    #[test]
    fn eco_turns_auto_detection_into_the_cpu_and_keeps_a_chosen_device() {
        let mut d = DetectionConfig::default();
        assert_eq!(d.device, DetectDevice::Auto);
        assert_eq!(d.device_for(false), DetectDevice::Auto);
        assert_eq!(d.device_for(true), DetectDevice::Cpu);
        d.device = DetectDevice::Gpu;
        assert_eq!(d.device_for(true), DetectDevice::Gpu, "an explicit choice");
        assert_eq!(d.device_for(false), DetectDevice::Gpu);
        d.device = DetectDevice::Cpu;
        assert_eq!(d.device_for(true), DetectDevice::Cpu);
        assert_eq!(d.device_for(false), DetectDevice::Cpu);
    }

    #[test]
    fn updates_default_to_auto_check_and_round_trip() {
        let c: Config = toml::from_str("version = 1\n").unwrap();
        assert_eq!(c.updates, UpdatesConfig::default());
        assert!(c.updates.auto_check);
        assert!(c.updates.auto_download);
        assert_eq!(c.updates.last_check, None);

        let mut c = Config::default();
        c.updates.auto_check = false;
        c.updates.auto_download = false;
        c.updates.last_check = Some(1_796_000_000);
        c.updates.skipped = Some("0.4.0".into());
        let back: Config = toml::from_str(&toml::to_string(&c).unwrap()).unwrap();
        assert_eq!(back.updates, c.updates);

        // A file with only `[updates]` keys keeps the other default.
        let c: Config = toml::from_str("[updates]\nlast_check = 5\n").unwrap();
        assert!(c.updates.auto_check);
        assert_eq!(c.updates.last_check, Some(5));
        assert_eq!(c.updates.skipped, None);
    }

    #[test]
    fn the_detection_device_defaults_to_auto_and_old_files_still_load() {
        // A file from before `device` existed, with the legacy `gpu` key.
        let c: Config =
            toml::from_str("version = 1\n[detection]\nenabled = true\ngpu = false\n").unwrap();
        assert_eq!(c.detection.device, DetectDevice::Auto);
        assert!(c.detection.enabled);

        for (text, device) in [
            ("auto", DetectDevice::Auto),
            ("gpu", DetectDevice::Gpu),
            ("cpu", DetectDevice::Cpu),
        ] {
            let c: Config =
                toml::from_str(&format!("version = 1\n[detection]\ndevice = \"{text}\"\n"))
                    .unwrap();
            assert_eq!(c.detection.device, device);
            let mut c = Config::default();
            c.detection.device = device;
            let s = toml::to_string(&c).unwrap();
            assert!(s.contains(&format!("device = \"{text}\"")), "{s}");
            let back: Config = toml::from_str(&s).unwrap();
            assert_eq!(back.detection.device, device);
        }
    }

    #[test]
    fn the_speed_presets_map_to_their_fps_pairs_and_a_custom_pair_matches_none() {
        let pairs = DetectSpeed::ALL.map(|s| (s.fps(), s.budget_fps()));
        assert_eq!(pairs, [(2.0, 8.0), (5.0, 15.0), (10.0, 30.0)]);
        let mut c = DetectionConfig::default();
        assert_eq!(c.speed(), Some(DetectSpeed::Balanced), "new installs");
        for s in DetectSpeed::ALL {
            c.set_speed(s);
            assert_eq!((c.fps, c.budget_fps), (s.fps(), s.budget_fps()));
            assert_eq!(c.speed(), Some(s));
        }
        // Hand-edited values: no preset is selected, and they are left alone.
        c.fps = 3.0;
        assert_eq!(c.speed(), None);
        c.fps = 10.0;
        c.budget_fps = 31.0;
        assert_eq!(c.speed(), None);
    }

    #[test]
    fn a_file_that_spells_out_the_old_default_speed_keeps_it() {
        let c: Config =
            toml::from_str("version = 1\n[detection]\nfps = 2.0\nbudget_fps = 8.0\n").unwrap();
        assert_eq!(c.detection.speed(), Some(DetectSpeed::Saver));
        // A file without the keys gets the new default.
        let c: Config = toml::from_str("version = 1\n[detection]\nenabled = true\n").unwrap();
        assert_eq!(c.detection.speed(), Some(DetectSpeed::Balanced));
    }

    #[test]
    fn detection_is_off_by_default_and_round_trips() {
        let c: Config = toml::from_str(
            "version = 1
",
        )
        .unwrap();
        assert_eq!(c.detection, DetectionConfig::default());
        assert!(!c.detection.enabled && !c.detection.notify && !c.detection.gpu);
        let id = DeviceId::lan("u1");
        assert_eq!(c.detection.camera(&id).mode, DetectMode::Off);

        let mut c = Config::default();
        c.detection.enabled = true;
        c.detection.motion_sensitivity = 0.8;
        let cam = CameraDetection {
            mode: DetectMode::Objects,
            animal: false,
            ..CameraDetection::default()
        };
        c.detection.set_camera(&id, cam);
        let s = toml::to_string(&c).unwrap();
        assert!(s.contains("mode = \"objects\""), "{s}");
        let back: Config = toml::from_str(&s).unwrap();
        assert_eq!(back.detection, c.detection);
        assert_eq!(back.detection.camera(&id), cam);

        // Setting a camera back to the defaults drops its entry.
        c.detection.set_camera(&id, CameraDetection::default());
        assert!(c.detection.cameras.is_empty());
    }

    #[test]
    fn no_secret_field_in_model() {
        let mut c = Config::default();
        c.camera.push(CameraConfig::new(
            DeviceId::lan("u1"),
            "Cổng trước",
            ProviderId::from("lan"),
            PresetKey::from("ezviz-h8c"),
            "192.168.1.20",
        ));
        c.bridges.insert(
            "fake".into(),
            BridgeConfig {
                enabled: true,
                accounts: vec![AccountMeta {
                    account_id: "acc-1".into(),
                    display_name: Some("Fake".into()),
                    credential_refs: vec!["bridge/fake/acc-1/token".into()],
                }],
            },
        );
        let s = toml::to_string(&c).unwrap();
        // `needs_secret` is a flag, not a secret, so keys are matched whole, not as substrings.
        let mut ks = Vec::new();
        keys(&toml::Value::Table(toml::from_str(&s).unwrap()), &mut ks);
        for k in &ks {
            let k = k.to_ascii_lowercase();
            assert!(
                !["secret", "code", "token", "key", "pwd", "pass"].contains(&k.as_str()),
                "secret-like key {k}"
            );
            assert!(!k.contains("password"), "secret-like key {k}");
        }
        assert!(!s.contains("FAKE"));
    }

    #[test]
    fn grid_serializes_as_tile_count_and_empty_slots_as_empty_string() {
        let l = Layout {
            version: 1,
            grid: Grid::G4,
            pages: vec![vec![Some(DeviceId::lan("a")), None]],
            fullscreen: Some((0, 1)),
            popups: BTreeMap::new(),
        };
        let s = toml::to_string(&l).unwrap();
        assert!(s.contains("grid = 4"), "{s}");
        assert!(s.contains(r#"["lan:a", ""]"#), "{s}");
        assert!(!s.contains("popups"), "{s}");
        assert_eq!(toml::from_str::<Layout>(&s).unwrap(), l);
        assert!(toml::from_str::<Layout>("grid = 5").is_err());
    }

    #[test]
    fn popup_rects_round_trip_and_support_negative_monitor_coordinates() {
        let mut l = Layout::default();
        l.popups.insert(
            "settings".into(),
            PopupRect {
                x: -640,
                y: 120,
                width: 720,
                height: 540,
            },
        );
        let s = toml::to_string(&l).unwrap();
        assert!(s.contains("[popups.settings]"), "{s}");
        let back: Layout = toml::from_str(&s).unwrap();
        assert_eq!(back, l);
    }

    #[test]
    fn clip_dir_round_trips_and_is_optional() {
        let old: Config = toml::from_str(
            "[recordings]
dir = 'E:/Rec'
",
        )
        .unwrap();
        assert_eq!(old.recordings.clip_dir, None);
        let mut c = Config::default();
        c.recordings.clip_dir = Some(PathBuf::from("E:/Clips"));
        let s = toml::to_string(&c).unwrap();
        assert!(s.contains("clip_dir"), "{s}");
        let back: Config = toml::from_str(&s).unwrap();
        assert_eq!(back.recordings.clip_dir, Some(PathBuf::from("E:/Clips")));
        assert!(
            !toml::to_string(&Config::default())
                .unwrap()
                .contains("clip_dir")
        );
    }

    #[test]
    fn notification_kinds_default_on_except_online() {
        let n = NotificationConfig::default();
        for k in [
            "motion",
            "person",
            "doorbell",
            "line_crossing",
            "smoke",
            "other",
        ] {
            assert!(n.kind_enabled(k), "{k}");
        }
        assert!(!n.kind_enabled("online"));
    }

    #[test]
    fn at_startup_defaults_to_summary_and_old_files_load() {
        assert_eq!(
            NotificationConfig::default().at_startup,
            StartupNotify::Summary
        );
        // A config written before the setting existed.
        let old: NotificationConfig = toml::from_str(
            "enabled = true
off_kinds = [\"online\"]
",
        )
        .unwrap();
        assert_eq!(old.at_startup, StartupNotify::Summary);
        assert!(old.enabled);
        let set: NotificationConfig = toml::from_str("at_startup = \"nothing\"\n").unwrap();
        assert_eq!(set.at_startup, StartupNotify::Nothing);
        let back = toml::to_string(&set).unwrap();
        assert!(back.contains("at_startup = \"nothing\""), "{back}");
    }

    #[test]
    fn legacy_allow_list_is_honoured_and_toggles_stay_consistent() {
        // An old file with only the allow-list: motion was turned off.
        let mut n: NotificationConfig = toml::from_str(
            "enabled = true
kinds = [\"person\"]
",
        )
        .unwrap();
        assert!(!n.kind_enabled("motion"));
        assert!(n.kind_enabled("person"));
        assert!(n.kind_enabled("pet"), "new kinds are on");
        n.set_kind_enabled("motion", true);
        assert!(n.kind_enabled("motion"));
        n.set_kind_enabled("pet", false);
        assert!(!n.kind_enabled("pet"));
        n.set_kind_enabled("person", false);
        assert!(!n.kind_enabled("person"));
        assert!(!n.kinds.iter().any(|k| k == "person"));
        n.set_kind_enabled("person", true);
        assert!(n.kind_enabled("person"));
        assert_eq!(n.off_kinds, vec!["online".to_string(), "pet".to_string()]);
    }

    #[test]
    fn schedule_time_parses_and_validates() {
        assert_eq!(
            ScheduleTime::parse("00:00"),
            Some(ScheduleTime { hour: 0, minute: 0 })
        );
        assert_eq!(
            ScheduleTime::parse("07:05"),
            Some(ScheduleTime { hour: 7, minute: 5 })
        );
        assert_eq!(
            ScheduleTime::parse("23:59"),
            Some(ScheduleTime {
                hour: 23,
                minute: 59
            })
        );
        assert_eq!(ScheduleTime::parse("7:00"), None);
        assert_eq!(
            ScheduleTime::parse_input("7:00"),
            Some(ScheduleTime { hour: 7, minute: 0 })
        );
        assert_eq!(ScheduleTime::parse("24:00"), None);
        assert_eq!(ScheduleTime::parse("12:60"), None);
        assert_eq!(ScheduleTime::parse("07:5"), None);
        assert_eq!(ScheduleTime::parse("7am"), None);
        assert_eq!(
            ScheduleTime { hour: 7, minute: 5 }.minutes_since_midnight(),
            425
        );
        assert_eq!(ScheduleTime { hour: 7, minute: 5 }.to_string(), "07:05");
    }

    #[test]
    fn preset_area_sync_is_off_by_default_and_round_trips() {
        let old: Config = toml::from_str(
            "version = 1
",
        )
        .unwrap();
        assert!(old.preset_area_sync.is_empty());
        assert!(!toml::to_string(&old).unwrap().contains("preset_area_sync"));

        let mut c = Config::default();
        c.preset_area_sync.insert("bridge:ezviz:fake".into());
        let back: Config = toml::from_str(&toml::to_string(&c).unwrap()).unwrap();
        assert_eq!(back.preset_area_sync, c.preset_area_sync);
    }

    #[test]
    fn preset_areas_default_and_round_trip() {
        let old: Config = toml::from_str(
            "version = 1
",
        )
        .unwrap();
        assert!(old.preset_areas.is_empty());
        assert!(!toml::to_string(&old).unwrap().contains("preset_areas"));

        let area = DetectionArea::from_cells(DetectionZone::Motion, 2, 3, "100011").unwrap();
        let mut c = Config::default();
        c.preset_areas.insert(
            "lan:6f1c".into(),
            BTreeMap::from([("2".to_owned(), PresetArea::from_area(&area))]),
        );
        let text = toml::to_string(&c).unwrap();
        assert!(text.contains("cells = \"100011\""), "{text}");
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(back.preset_areas, c.preset_areas);
        assert_eq!(back.preset_areas["lan:6f1c"]["2"].to_area(), Some(area));

        // `kind` may be left out: it defaults to motion.
        let minimal: Config = toml::from_str(
            "[preset_areas.\"lan:6f1c\".\"1\"]
rows = 1
cols = 2
cells = \"01\"
",
        )
        .unwrap();
        let a = minimal.preset_areas["lan:6f1c"]["1"].to_area().unwrap();
        assert_eq!(a.zone(), DetectionZone::Motion);
        assert!(a.get(0, 1));
    }

    #[test]
    fn a_dropped_preset_area_is_logged_with_its_preset_but_not_the_device_key() {
        #[derive(Clone, Default)]
        struct Buf(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);
        impl std::io::Write for Buf {
            fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(b);
                Ok(b.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let buf = Buf::default();
        let w = buf.clone();
        let sub = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(move || w.clone())
            .finish();
        let c: Config = tracing::subscriber::with_default(sub, || {
            toml::from_str(
                r#"
[preset_areas."lan:6f1c"."7"]
rows = 1
cols = 2
cells = "1"
"#,
            )
            .unwrap()
        });
        assert!(c.preset_areas.is_empty());
        let log = String::from_utf8(buf.0.lock().unwrap().clone()).unwrap();
        assert_eq!(log.matches("ignored").count(), 1, "{log}");
        assert!(
            log.contains("preset=7") && log.contains("camera=0"),
            "{log}"
        );
        assert!(
            !log.contains("6f1c"),
            "the device key stays out of the log: {log}"
        );
    }

    #[test]
    fn preset_areas_drop_bad_entries_but_keep_the_rest() {
        let c: Config = toml::from_str(
            r#"
[preset_areas."lan:6f1c"."1"]
rows = 1
cols = 2
cells = "10"

[preset_areas."lan:6f1c"."2"]
rows = 1
cols = 2
cells = "1"

[preset_areas."lan:6f1c"."3"]
kind = "smoke"
rows = 1
cols = 1
cells = "1"

[preset_areas."lan:6f1c"."4"]
rows = 0
cols = 0
cells = ""

[preset_areas."lan:6f1c"."5"]
rows = "two"

[preset_areas."lan:beef"."1"]
rows = 1
cols = 1
cells = "x"

[preset_areas]
"lan:cafe" = 3
"#,
        )
        .unwrap();
        assert_eq!(c.preset_areas.len(), 1, "{:?}", c.preset_areas);
        let areas = &c.preset_areas["lan:6f1c"];
        assert_eq!(areas.keys().collect::<Vec<_>>(), ["1"]);
    }

    #[test]
    fn preset_schedules_default_and_round_trip() {
        let old: Config = toml::from_str("version = 1\n").unwrap();
        assert!(old.preset_schedules.is_empty());

        let mut c = Config::default();
        c.preset_schedules.insert(
            "lan:6f1c".into(),
            CameraPresetSchedule {
                enabled: true,
                entries: vec![
                    PresetScheduleEntry {
                        time: ScheduleTime::new(7, 0).unwrap(),
                        days: Weekday::ALL.to_vec(),
                        preset: 1,
                        enabled: true,
                    },
                    PresetScheduleEntry {
                        time: ScheduleTime::new(17, 30).unwrap(),
                        days: vec![Weekday::Mon, Weekday::Wed, Weekday::Fri],
                        preset: 3,
                        enabled: false,
                    },
                ],
            },
        );
        let text = toml::to_string(&c).unwrap();
        assert!(text.contains("time = \"07:00\""), "{text}");
        assert!(text.contains("time = \"17:30\""), "{text}");
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(back.preset_schedules, c.preset_schedules);

        // Minimal entry omits days and enabled: both default to every day and true.
        let minimal: Config = toml::from_str(
            "[preset_schedules.\"lan:6f1c\"]\n\
             [[preset_schedules.\"lan:6f1c\".entries]]\n\
             time = \"08:15\"\n\
             preset = 2\n",
        )
        .unwrap();
        let sched = &minimal.preset_schedules["lan:6f1c"];
        assert!(sched.enabled);
        assert_eq!(sched.entries.len(), 1);
        assert_eq!(sched.entries[0].time, ScheduleTime::new(8, 15).unwrap());
        assert_eq!(sched.entries[0].days, Weekday::ALL.to_vec());
        assert_eq!(sched.entries[0].preset, 2);
        assert!(sched.entries[0].enabled);
    }

    #[test]
    fn preset_schedules_drop_bad_entries_but_keep_the_rest() {
        // A bad time, a bad weekday and a wrong type each drop only their own entry.
        let c: Config = toml::from_str(
            r#"
[[camera]]
id = "lan:6f1c"
name = "Front gate"
provider = "lan"
preset = "ezviz-h8c"
host = "192.0.2.20"

[preset_schedules."lan:6f1c"]
enabled = false
[[preset_schedules."lan:6f1c".entries]]
time = "25:00"
preset = 1
[[preset_schedules."lan:6f1c".entries]]
time = "7:00"
preset = 1
[[preset_schedules."lan:6f1c".entries]]
time = "09:00"
days = ["funday"]
[[preset_schedules."lan:6f1c".entries]]
time = "10:00"
preset = "two"
[[preset_schedules."lan:6f1c".entries]]
time = "18:30"
preset = 4

[preset_schedules."lan:beef"]
enabled = "maybe"

[preset_schedules."lan:cafe"]
[[preset_schedules."lan:cafe".entries]]
time = "06:00"
"#,
        )
        .unwrap();
        assert_eq!(c.camera.len(), 1, "the rest of the config must survive");
        // The schedule with a wrong-typed master flag is dropped whole.
        assert_eq!(c.preset_schedules.len(), 2);
        let sched = &c.preset_schedules["lan:6f1c"];
        assert!(!sched.enabled);
        assert_eq!(sched.entries.len(), 1);
        assert_eq!(sched.entries[0].time, ScheduleTime::new(18, 30).unwrap());
        assert_eq!(sched.entries[0].preset, 4);
        assert_eq!(c.preset_schedules["lan:cafe"].entries.len(), 1);
    }

    #[test]
    fn tray_settings_default_to_off_and_round_trip() {
        let def = Config::default();
        assert!(!def.ui.close_to_tray);
        assert!(!def.ui.start_minimized);

        // Older config files without tray keys keep both off.
        let old: Config = toml::from_str("[ui]\nlanguage = \"en\"\n").unwrap();
        assert!(!old.ui.close_to_tray);
        assert!(!old.ui.start_minimized);

        // Explicit values round-trip cleanly.
        let mut cfg = Config::default();
        cfg.ui.close_to_tray = true;
        cfg.ui.start_minimized = true;
        let text = toml::to_string(&cfg).unwrap();
        let back: Config = toml::from_str(&text).unwrap();
        assert!(back.ui.close_to_tray);
        assert!(back.ui.start_minimized);
    }

    #[test]
    fn mute_live_while_talking_defaults_off_and_round_trips() {
        // Older config files without the key keep full-duplex talk (ADR-0054).
        let old: Config = toml::from_str("[media]\ndecode = \"auto\"\n").unwrap();
        assert!(!old.media.mute_live_while_talking);

        let mut cfg = Config::default();
        cfg.media.mute_live_while_talking = true;
        let back: Config = toml::from_str(&toml::to_string(&cfg).unwrap()).unwrap();
        assert!(back.media.mute_live_while_talking);
    }

    #[test]
    fn decode_modes_round_trip_and_old_files_load_unchanged() {
        // Old files only ever held `auto` or `cpu`; they load as before.
        for (text, mode) in [("auto", DecodeMode::Auto), ("cpu", DecodeMode::Cpu)] {
            let old: Config = toml::from_str(&format!("[media]\ndecode = \"{text}\"\n")).unwrap();
            assert_eq!(old.media.decode, mode);
            assert_eq!(old.media.decode_adapter, None);
        }
        let none: Config = toml::from_str("[media]\n").unwrap();
        assert_eq!(none.media.decode, DecodeMode::Auto);

        for mode in [DecodeMode::Auto, DecodeMode::Gpu, DecodeMode::Cpu] {
            let mut cfg = Config::default();
            cfg.media.decode = mode;
            let saved = toml::to_string(&cfg).unwrap();
            let back: Config = toml::from_str(&saved).unwrap();
            assert_eq!(back.media.decode, mode, "{saved}");
        }
    }

    #[test]
    fn gpu_mode_is_written_as_auto_plus_a_flag_and_never_as_gpu() {
        let mut cfg = Config::default();
        cfg.media.decode = DecodeMode::Gpu;
        let saved = toml::to_string(&cfg).unwrap();
        assert!(saved.contains("decode = \"auto\""), "{saved}");
        assert!(saved.contains("decode_force_gpu = true"), "{saved}");
        assert!(!saved.contains("\"gpu\""), "{saved}");

        // The flag is absent in the other two modes.
        for mode in [DecodeMode::Auto, DecodeMode::Cpu] {
            cfg.media.decode = mode;
            let saved = toml::to_string(&cfg).unwrap();
            assert!(!saved.contains("decode_force_gpu"), "{saved}");
        }
    }

    #[test]
    fn the_force_flag_only_counts_with_auto_and_a_plain_gpu_value_is_still_read() {
        let read = |body: &str| -> DecodeMode {
            toml::from_str::<Config>(&format!("[media]\n{body}"))
                .unwrap()
                .media
                .decode
        };
        assert_eq!(read("decode_force_gpu = true\n"), DecodeMode::Gpu);
        assert_eq!(
            read("decode = \"auto\"\ndecode_force_gpu = true\n"),
            DecodeMode::Gpu
        );
        assert_eq!(
            read("decode = \"auto\"\ndecode_force_gpu = false\n"),
            DecodeMode::Auto
        );
        // CPU wins over the flag.
        assert_eq!(
            read("decode = \"cpu\"\ndecode_force_gpu = true\n"),
            DecodeMode::Cpu
        );
        // Robustness: a hand-edited `decode = "gpu"` still loads.
        assert_eq!(read("decode = \"gpu\"\n"), DecodeMode::Gpu);
    }

    #[test]
    fn a_gpu_mode_file_still_loads_under_the_previous_schema() {
        // The schema of the build before `DecodeMode::Gpu`: only `auto | cpu`, and no
        // `deny_unknown_fields`, so unknown keys are ignored (store.rs only warns about them).
        #[derive(Debug, Deserialize, PartialEq, Eq)]
        #[serde(rename_all = "lowercase")]
        enum OldDecode {
            Auto,
            Cpu,
        }
        #[derive(Debug, Deserialize)]
        #[serde(default)]
        struct OldMedia {
            decode: OldDecode,
            mute_live_while_talking: bool,
        }
        impl Default for OldMedia {
            fn default() -> Self {
                Self {
                    decode: OldDecode::Auto,
                    mute_live_while_talking: false,
                }
            }
        }
        #[derive(Debug, Default, Deserialize)]
        #[serde(default)]
        struct OldConfig {
            media: OldMedia,
        }

        // Parse the way store.rs does: text -> toml::Table -> Value -> try_into.
        let old_load = |text: &str| -> OldConfig {
            let table: toml::Table = toml::from_str(text).unwrap();
            toml::Value::Table(table).try_into().unwrap()
        };

        let mut cfg = Config::default();
        cfg.media.decode = DecodeMode::Gpu;
        cfg.media.decode_adapter = Some("10de-2484-146b1458-a1".into());
        cfg.media.mute_live_while_talking = true;
        let saved = toml::to_string(&cfg).unwrap();
        let old = old_load(&saved);
        assert_eq!(old.media.decode, OldDecode::Auto, "{saved}");
        assert!(old.media.mute_live_while_talking, "{saved}");

        // CPU stays CPU for the old build.
        cfg.media.decode = DecodeMode::Cpu;
        let old = old_load(&toml::to_string(&cfg).unwrap());
        assert_eq!(old.media.decode, OldDecode::Cpu);
    }

    #[test]
    fn decode_adapter_is_absent_by_default_and_round_trips() {
        let cfg = Config::default();
        assert_eq!(cfg.media.decode_adapter, None);
        let text = toml::to_string(&cfg).unwrap();
        assert!(!text.contains("decode_adapter"), "{text}");

        let mut cfg = Config::default();
        cfg.media.decode = DecodeMode::Gpu;
        cfg.media.decode_adapter = Some("10de-2484-146b1458-a1#1".into());
        let text = toml::to_string(&cfg).unwrap();
        assert!(
            text.contains("decode_adapter = \"10de-2484-146b1458-a1#1\""),
            "{text}"
        );
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(back.media.decode, DecodeMode::Gpu);
        assert_eq!(
            back.media.decode_adapter.as_deref(),
            Some("10de-2484-146b1458-a1#1")
        );
    }

    #[test]
    fn sharper_zoom_defaults_to_auto_and_round_trips() {
        let old: Config = toml::from_str("[media]\ndecode = \"auto\"\n").unwrap();
        assert_eq!(old.media.sharper_zoom, SharperZoom::Auto);

        let mut cfg = Config::default();
        cfg.media.sharper_zoom = SharperZoom::Off;
        let text = toml::to_string(&cfg).unwrap();
        assert!(text.contains("sharper_zoom = \"off\""), "{text}");
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(back.media.sharper_zoom, SharperZoom::Off);
    }

    #[test]
    fn areas_default_empty_round_trip_and_sanitize_on_load() {
        use crate::areas::MapRect;

        // Old config without `areas` migrates cleanly with no areas.
        let old: Config = toml::from_str("version = 1\n[ui]\nlanguage = \"en\"\n").unwrap();
        assert!(old.areas.is_empty());
        assert!(old.map_cameras.is_empty());

        let mut map_cameras = BTreeMap::new();
        map_cameras.insert("lan:1".into(), MapPoint { x: 180.0, y: 140.0 });
        let cfg = Config {
            areas: vec![
                Area {
                    id: "area:garden".into(),
                    name: "Sân vườn".into(),
                    cameras: vec![DeviceId::new("lan:1"), DeviceId::new("lan:2")],
                    map_rect: Some(MapRect {
                        x: 40.0,
                        y: 40.0,
                        w: 320.0,
                        h: 240.0,
                    }),
                },
                Area {
                    id: "area:front".into(),
                    name: "Front".into(),
                    cameras: vec![],
                    map_rect: None,
                },
            ],
            map_cameras,
            ..Config::default()
        };
        let text = toml::to_string(&cfg).unwrap();
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(back.areas, cfg.areas);
        assert_eq!(back.map_cameras, cfg.map_cameras);

        // Malformed area entries and duplicate camera assignments are cleaned up leniently
        // without failing the rest of the config.
        let messy: Config = toml::from_str(
            r#"
version = 2

[[camera]]
id = "lan:1"
name = "Garden 1"
provider = "lan"
preset = "ezviz-h8c"
host = "192.0.2.10"

[[areas]]
id = "area:1"
name = "Garden"
cameras = ["lan:1", "lan:2", "lan:1"]

[[areas]]
id = "area:bad"
name = 42

[[areas]]
id = "area:2"
name = "Front"
cameras = ["lan:2", "lan:3"]

[map_cameras]
"lan:1" = { x = 150.0, y = 210.0 }
"lan:bad" = "nope"
"lan:nan" = { x = nan, y = 10.0 }
"#,
        )
        .unwrap();
        assert_eq!(messy.camera.len(), 1);
        assert_eq!(
            messy.areas,
            vec![
                Area {
                    id: "area:1".into(),
                    name: "Garden".into(),
                    cameras: vec![DeviceId::new("lan:1"), DeviceId::new("lan:2")],
                    map_rect: None,
                },
                Area {
                    id: "area:2".into(),
                    name: "Front".into(),
                    cameras: vec![DeviceId::new("lan:3")],
                    map_rect: None,
                },
            ]
        );
        assert_eq!(
            messy.map_cameras.get("lan:1"),
            Some(&MapPoint { x: 150.0, y: 210.0 })
        );
        assert_eq!(messy.map_cameras.len(), 1);
    }

    #[test]
    fn areas_wrong_top_level_type_does_not_corrupt_config() {
        let c: Config =
            toml::from_str("version = 2\nareas = \"not-a-list\"\nmap_cameras = \"not-a-table\"\n")
                .unwrap();
        assert!(c.areas.is_empty());
        assert!(c.map_cameras.is_empty());
    }

    #[test]
    fn audio_is_off_by_default_and_round_trips() {
        let c: Config = toml::from_str("version = 2\n").unwrap();
        assert!(c.audio.is_default());
        let id = DeviceId::new("lan:one");
        let mut audio = AudioConfig::default();
        audio.set_camera(
            &id,
            CameraAudio {
                speech: true,
                sensitivity: AudioSensitivity::High,
                cooldown_s: 120,
            },
        );
        let mut c = Config::default();
        c.audio = audio;
        let back: Config = toml::from_str(&toml::to_string(&c).unwrap()).unwrap();
        assert_eq!(back.audio.camera(&id).cooldown_s, 120);
        assert!(back.audio.camera(&id).speech);
    }
}
