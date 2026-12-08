//! Typed params and results for every camdeck-bridge/1 method (bp §4–§9).
//!
//! All structs use camelCase on the wire and ignore unknown fields (bp §3, §4.2).

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

// ---- Method names -----------------------------------------------------------------------

/// `initialize` request (bp §4.1).
pub const INITIALIZE: &str = "initialize";
/// `initialized` notification.
pub const INITIALIZED: &str = "initialized";
/// `shutdown` request.
pub const SHUTDOWN: &str = "shutdown";
/// `exit` notification.
pub const EXIT: &str = "exit";
/// `$/ping` request (bp §9).
pub const PING: &str = "$/ping";
/// `login.start` request (bp §6.1).
pub const LOGIN_START: &str = "login.start";
/// `login.submit` request.
pub const LOGIN_SUBMIT: &str = "login.submit";
/// `login.cancel` request.
pub const LOGIN_CANCEL: &str = "login.cancel";
/// `account.connect` request (bp §6.2).
pub const ACCOUNT_CONNECT: &str = "account.connect";
/// `account.disconnect` request.
pub const ACCOUNT_DISCONNECT: &str = "account.disconnect";
/// `account.logout` request.
pub const ACCOUNT_LOGOUT: &str = "account.logout";
/// `account.state` notification.
pub const ACCOUNT_STATE: &str = "account.state";
/// `account.credentialsUpdated` notification.
pub const ACCOUNT_CREDENTIALS_UPDATED: &str = "account.credentialsUpdated";
/// `devices.list` request (bp §6.3).
pub const DEVICES_LIST: &str = "devices.list";
/// `devices.changed` notification.
pub const DEVICES_CHANGED: &str = "devices.changed";
/// `stream.open` request (bp §7.1).
pub const STREAM_OPEN: &str = "stream.open";
/// `stream.close` request (bp §7.2).
pub const STREAM_CLOSE: &str = "stream.close";
/// `stream.keepalive` request.
pub const STREAM_KEEPALIVE: &str = "stream.keepalive";
/// `stream.ended` notification.
pub const STREAM_ENDED: &str = "stream.ended";
/// `ptz.move` request (bp §8).
pub const PTZ_MOVE: &str = "ptz.move";
/// `ptz.stop` request.
pub const PTZ_STOP: &str = "ptz.stop";
/// `ptz.point` request (bp §8, v1.2): centre the camera on normalized image coordinates.
pub const PTZ_POINT: &str = "ptz.point";
/// `ptz.presets.list` request.
pub const PTZ_PRESETS_LIST: &str = "ptz.presets.list";
/// `ptz.presets.goto` request.
pub const PTZ_PRESETS_GOTO: &str = "ptz.presets.goto";
/// `ptz.presets.set` request (optional; bridges without it answer −32010).
pub const PTZ_PRESETS_SET: &str = "ptz.presets.set";
/// `ptz.presets.remove` request (optional; bridges without it answer −32010).
pub const PTZ_PRESETS_REMOVE: &str = "ptz.presets.remove";
/// `ptz.presets.rename` request (optional; bridges without it answer −32010).
pub const PTZ_PRESETS_RENAME: &str = "ptz.presets.rename";
/// `snapshot.get` request.
pub const SNAPSHOT_GET: &str = "snapshot.get";
/// `events.subscribe` request (bp §8, v1.1).
pub const EVENTS_SUBSCRIBE: &str = "events.subscribe";
/// `events.unsubscribe` request.
pub const EVENTS_UNSUBSCRIBE: &str = "events.unsubscribe";
/// `events.list` request: paged alarm history, newest first.
pub const EVENTS_LIST: &str = "events.list";
/// `events.picture` request: the still picture for one alarm.
pub const EVENTS_PICTURE: &str = "events.picture";
/// `event.alarm` notification (bridge → core): a new alarm.
pub const EVENT_ALARM: &str = "event.alarm";
/// `audio.talk.open` request [reserved].
pub const AUDIO_TALK_OPEN: &str = "audio.talk.open";
/// `playback.list` request.
pub const PLAYBACK_LIST: &str = "playback.list";
/// `playback.open` request.
pub const PLAYBACK_OPEN: &str = "playback.open";
/// `settings.get` request (v1.2).
pub const SETTINGS_GET: &str = "settings.get";
/// `settings.set` request (v1.2).
pub const SETTINGS_SET: &str = "settings.set";
/// `device.reboot` request (v1.2): restart one device. Gated on
/// `deviceSettings.reboot`; an action, so it has no [`SettingKey`].
pub const DEVICE_REBOOT: &str = "device.reboot";
/// `device.storage` request (v1.2): the state of each storage card. Gated on
/// `deviceSettings.storage`; a list of records, so it has no [`SettingKey`].
pub const DEVICE_STORAGE: &str = "device.storage";
/// `$/fake.ptzState` notification, fake bridge only (bp §13 Check 9).
pub const FAKE_PTZ_STATE: &str = "$/fake.ptzState";

// ---- Common -----------------------------------------------------------------------------

/// `{}`: params and result of `$/ping`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Empty {}

/// A secret value; the only shape in which a secret may appear on the wire (bp §5).
/// `Debug` never prints the value.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SecretValue {
    /// The plaintext secret.
    pub secret: String,
}

impl std::fmt::Debug for SecretValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(r#"{"secret":"[REDACTED]"}"#)
    }
}

/// Params naming one account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct AccountIdParams {
    /// Account id.
    pub account_id: String,
}

/// Params naming one device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct DeviceIdParams {
    /// Device id (`<bridgeId>:<vendorDeviceId>`).
    pub device_id: String,
}

/// Params naming one stream session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SessionParams {
    /// Session id.
    pub session_id: String,
}

// ---- Initialize (bp §4.1) ---------------------------------------------------------------

/// `initialize` params.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct InitializeParams {
    /// Supported protocol versions, newest first.
    pub protocol_versions: Vec<String>,
    /// The core's name and version.
    #[serde(default)]
    pub core: CoreInfo,
    /// UI locale, such as `vi-VN`.
    #[serde(default)]
    pub locale: String,
    /// Per-bridge data directory.
    #[serde(default)]
    pub data_dir: String,
    /// Log level for stderr.
    #[serde(default)]
    pub log_level: String,
    /// Optional features the core understands (v1.2, bp §4.3). Absent means none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub features: Vec<String>,
}

/// Core identity in `initialize`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CoreInfo {
    /// Product name.
    pub name: String,
    /// Version.
    pub version: String,
}

/// `initialize` result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct InitializeResult {
    /// The negotiated version.
    pub protocol_version: String,
    /// Bridge identity.
    pub bridge: BridgeInfo,
    /// Upper bound of what any device of this bridge can do.
    #[serde(default)]
    pub capabilities: BridgeCapabilities,
    /// The subset of the offered features the bridge will use (v1.2, bp §4.3).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub features: Vec<String>,
}

/// Feature `settings` (v1.2): the bridge answers `settings.get`/`settings.set`.
pub const FEATURE_SETTINGS: &str = "settings";

/// The features both sides use: those in `offered` that `supported` also names, in the
/// order offered, without duplicates. Each side runs it, so a peer that echoes a feature
/// nobody offered gains nothing.
pub fn negotiate_features<S: AsRef<str>>(offered: &[S], supported: &[&str]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for f in offered.iter().map(AsRef::as_ref) {
        if supported.contains(&f) && !out.iter().any(|o| o == f) {
            out.push(f.to_owned());
        }
    }
    out
}

/// Bridge identity in the `initialize` result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BridgeInfo {
    /// Bridge id; the prefix of every device id.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Version.
    pub version: String,
}

/// `data` of the −32001 Incompatible error.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct IncompatibleData {
    /// Versions the bridge supports.
    pub supported: Vec<String>,
}

/// Bridge capabilities. An absent capability means "not supported".
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct BridgeCapabilities {
    /// Login and account support.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<AccountCaps>,
    /// Device listing support.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub devices: Option<DevicesCaps>,
    /// Live stream descriptor kinds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live: Option<LiveKindsCaps>,
    /// PTZ.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ptz: Option<PtzCaps>,
    /// Snapshot.
    #[serde(default)]
    pub snapshot: bool,
    /// Audio [reserved].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio: Option<AudioCaps>,
    /// Playback.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playback: Option<PlaybackCaps>,
    /// Events [reserved].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub events: Option<EventCaps>,
    /// Capability v2 flags (v1.2), flattened into this object.
    #[serde(flatten)]
    pub controls: ControlCaps,
}

/// Account capabilities.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct AccountCaps {
    /// Supported login flows, such as `user_input`.
    #[serde(default)]
    pub login_flows: Vec<String>,
    /// Whether more than one account may be connected.
    #[serde(default)]
    pub multi_account: bool,
}

/// Device listing capabilities.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct DevicesCaps {
    /// `devices.list` is supported.
    #[serde(default)]
    pub list: bool,
    /// `devices.changed` is sent.
    #[serde(default)]
    pub change_notifications: bool,
}

/// Live descriptor kinds a bridge can return. Strings, so a newer MINOR kind is tolerated.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LiveKindsCaps {
    /// Kinds such as `rtsp`.
    #[serde(default)]
    pub kinds: Vec<String>,
}

/// PTZ capabilities.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PtzCaps {
    /// Continuous move.
    #[serde(default)]
    pub continuous: bool,
    /// Presets.
    #[serde(default)]
    pub presets: bool,
    /// Absolute move [reserved].
    #[serde(default)]
    pub absolute: bool,
    /// Relative move [reserved].
    #[serde(default)]
    pub relative: bool,
    /// Tap a point of the picture to turn the camera towards it (v1.2).
    #[serde(default, rename = "tapToPoint", skip_serializing_if = "is_false")]
    pub tap_to_point: bool,
    /// `ptz.presets.list` answers with names, read-only: without `presets` the presets cannot
    /// be gone to or changed. Optional flag within v1.2; older hosts ignore it (ADR-0059).
    #[serde(default, rename = "presetNames", skip_serializing_if = "is_false")]
    pub preset_names: bool,
}

/// Audio capabilities [reserved].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AudioCaps {
    /// Listen.
    #[serde(default)]
    pub listen: bool,
    /// Talk.
    #[serde(default)]
    pub talk: bool,
}

/// Playback capabilities.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackCaps {
    /// SD card playback.
    #[serde(default)]
    pub sd: bool,
    /// Cloud playback.
    #[serde(default)]
    pub cloud: bool,
    /// Whether an SD card is known to be inserted: `true`, `false`, or absent when the bridge
    /// has not read the card state (ADR-0049). `sd` stays true so older hosts keep working.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sd_card: Option<bool>,
}

/// Event capabilities (ADR-0016).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct EventCaps {
    /// Event kinds such as `motion`, `person`, `vehicle`, `sound`, `doorbell`.
    #[serde(default)]
    pub kinds: Vec<String>,
}

// Serde `skip_serializing_if` passes a reference.
#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_false(b: &bool) -> bool {
    !*b
}

/// Capability v2 flags (bp §5, v1.2). A flag is false when absent; unknown flags are
/// ignored. Every flag except `clipExport` and `reboot`/`storage` has a [`SettingKey`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ControlCaps {
    /// Privacy mode (lens cover).
    #[serde(default, skip_serializing_if = "is_false")]
    pub privacy: bool,
    /// Siren.
    #[serde(default, skip_serializing_if = "is_false")]
    pub siren: bool,
    /// Alarm light (strobe or spotlight).
    #[serde(default, skip_serializing_if = "is_false")]
    pub alarm_light: bool,
    /// Image flip.
    #[serde(default, skip_serializing_if = "is_false")]
    pub image_flip: bool,
    /// Night vision mode.
    #[serde(default, skip_serializing_if = "is_false")]
    pub night_vision: bool,
    /// Supported canonical night vision modes (`smart`, `color`, `ir`, `off`). Absent means
    /// the standard set when `nightVision` is true.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub night_vision_modes: Vec<String>,
    /// Motion detection sensitivity.
    #[serde(default, skip_serializing_if = "is_false")]
    pub detection_sensitivity: bool,
    /// Human detection on/off.
    #[serde(default, skip_serializing_if = "is_false")]
    pub human_detection: bool,
    /// Vehicle detection on/off.
    #[serde(default, skip_serializing_if = "is_false")]
    pub vehicle_detection: bool,
    /// Defence (arm/disarm) mode.
    #[serde(default, skip_serializing_if = "is_false")]
    pub defence_mode: bool,
    /// Auto tracking.
    #[serde(default, skip_serializing_if = "is_false")]
    pub tracking: bool,
    /// Device housekeeping.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_settings: Option<DeviceSettingsCaps>,
    /// Export a recorded clip to a file.
    #[serde(default, skip_serializing_if = "is_false")]
    pub clip_export: bool,
    /// Alert detection area, read and written as the `detectionArea` setting (v1.3).
    #[serde(default, skip_serializing_if = "is_false")]
    pub detection_area: bool,
}

/// Device housekeeping capabilities (v1.2).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct DeviceSettingsCaps {
    /// Remote reboot.
    #[serde(default)]
    pub reboot: bool,
    /// Storage status and format.
    #[serde(default)]
    pub storage: bool,
    /// Status LED on/off.
    #[serde(default)]
    pub status_led: bool,
}

/// State of one storage card (`device.storage`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum StorageState {
    /// Mounted and usable.
    Normal,
    /// Present but needs formatting before use.
    Unformatted,
    /// Being formatted now.
    Formatting,
    /// No card in the slot.
    Absent,
    /// Present but failing, or a state the bridge does not know.
    Error,
}

/// One storage card in a `device.storage` result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct StorageCard {
    /// Slot index as the vendor reports it.
    #[serde(default)]
    pub index: u32,
    /// Vendor name of the card, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Card state.
    pub state: StorageState,
    /// Capacity in bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_bytes: Option<u64>,
    /// Free space in bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub free_bytes: Option<u64>,
    /// Format progress in percent while `state` is `formatting`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format_progress: Option<u8>,
}

/// `device.storage` result. An empty list means the device has no card slot data.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct StorageResult {
    /// One entry per card slot.
    #[serde(default)]
    pub cards: Vec<StorageCard>,
}

// ---- Login (bp §6.1) --------------------------------------------------------------------

/// `login.start` params.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LoginStartParams {
    /// Login flow, such as `user_input`.
    pub flow: String,
}

/// `login.submit` params.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct LoginSubmitParams {
    /// Login id from the previous step.
    pub login_id: String,
    /// Field values; `secret` fields as [`SecretValue`].
    pub values: BTreeMap<String, LoginValue>,
}

/// One submitted login field value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum LoginValue {
    /// A `secret` field.
    Secret(SecretValue),
    /// A `text` field.
    Text(String),
}

/// `login.cancel` params.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct LoginCancelParams {
    /// Login id.
    pub login_id: String,
}

/// A login step: the result of `login.start` and `login.submit`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "step",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum LoginStep {
    /// Ask the user for field values.
    UserInput {
        /// Login id.
        login_id: String,
        /// Fields to show.
        fields: Vec<LoginField>,
        /// Error from the previous submit, if any.
        #[serde(default)]
        error: Option<String>,
    },
    /// Show a QR code, code or URL and wait [reserved].
    DisplayAndWait {
        /// Login id.
        login_id: String,
        /// What to show.
        display: LoginDisplay,
        /// When the display expires.
        #[serde(default)]
        expires_at: Option<String>,
    },
    /// Login finished.
    Complete {
        /// Login id.
        login_id: String,
        /// The new account's id.
        account_id: String,
        /// Display name, such as an e-mail address.
        #[serde(default)]
        display_name: Option<String>,
        /// Credentials the core stores.
        #[serde(default)]
        credentials: BTreeMap<String, SecretValue>,
    },
}

/// One login form field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LoginField {
    /// Field name, the key in `login.submit` values.
    pub name: String,
    /// Label.
    pub label: String,
    /// Field kind.
    pub kind: FieldKind,
    /// Image the user reads the answer from; set on `captcha` fields.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<LoginImage>,
}

/// An image shown with a login field. `Debug` hides the bytes.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LoginImage {
    /// `image/png` or `image/jpeg`.
    pub mime: String,
    /// Standard base64 of the image file.
    pub data: String,
}

impl std::fmt::Debug for LoginImage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoginImage")
            .field("mime", &self.mime)
            .field("data", &format_args!("<{} base64 chars>", self.data.len()))
            .finish()
    }
}

/// Login field kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FieldKind {
    /// Plain text.
    Text,
    /// Submitted as a [`SecretValue`].
    Secret,
    /// The answer to the field's `image`, shown as plain text and submitted as a
    /// [`SecretValue`]. An empty answer asks for a new image.
    Captcha,
}

/// What a `display_and_wait` step shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LoginDisplay {
    /// `qr`, `code` or `url`.
    pub kind: String,
    /// The value to show.
    pub value: String,
}

// ---- Accounts (bp §6.2) -----------------------------------------------------------------

/// `account.connect` params.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct AccountConnectParams {
    /// Account id.
    pub account_id: String,
    /// Stored credentials.
    #[serde(default)]
    pub credentials: BTreeMap<String, SecretValue>,
}

/// `account.disconnect` params.
pub type AccountDisconnectParams = AccountIdParams;
/// `account.logout` params.
pub type AccountLogoutParams = AccountIdParams;

/// `account.state` notification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct AccountState {
    /// Account id.
    pub account_id: String,
    /// New state.
    pub state: AccountStateKind,
    /// Detail for the user.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// The core must not reconnect on its own.
    #[serde(default)]
    pub block_auto_reconnect: bool,
}

/// Account connection state (bp §6.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AccountStateKind {
    /// Connecting.
    Connecting,
    /// Connected.
    Connected,
    /// Temporarily disconnected; the bridge retries.
    TransientDisconnect,
    /// Credentials rejected.
    BadCredentials,
    /// Logged out.
    LoggedOut,
    /// Anything else.
    UnknownError,
}

/// `account.credentialsUpdated` notification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CredentialsUpdated {
    /// Account id.
    pub account_id: String,
    /// Without `ref`: new account credentials. With `ref`: the named secret.
    pub credentials: BTreeMap<String, SecretValue>,
    /// Name of a stored secret, `[a-z0-9._-]{1,64}`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub r#ref: Option<String>,
}

// ---- Devices (bp §5.1, §6.3) ------------------------------------------------------------

/// `devices.list` params.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct DevicesListParams {
    /// Limit to one account.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
}

/// `devices.list` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DevicesList {
    /// Devices.
    pub devices: Vec<WireDevice>,
}

/// A device as the bridge reports it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct WireDevice {
    /// Device id (`<bridgeId>:<vendorDeviceId>`).
    pub id: String,
    /// Owning account.
    pub account_id: String,
    /// Display name.
    pub name: String,
    /// Manufacturer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manufacturer: Option<String>,
    /// Model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Firmware version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub firmware: Option<String>,
    /// Serial number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub serial: Option<String>,
    /// Wi-Fi signal strength in percent (0-100), when the vendor reports it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wifi_signal: Option<u8>,
    /// Online now.
    pub online: bool,
    /// What this device can do; a subset of the bridge capabilities.
    #[serde(default)]
    pub capabilities: DeviceCapabilities,
}

/// Device capabilities. An absent capability means "not supported".
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DeviceCapabilities {
    /// Live streams.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live: Option<DeviceLiveCaps>,
    /// PTZ.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ptz: Option<PtzCaps>,
    /// Snapshot.
    #[serde(default)]
    pub snapshot: bool,
    /// Audio [reserved].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio: Option<AudioCaps>,
    /// Playback.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playback: Option<PlaybackCaps>,
    /// Events [reserved].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub events: Option<EventCaps>,
    /// Capability v2 flags (v1.2), flattened into this object.
    #[serde(flatten)]
    pub controls: ControlCaps,
}

/// Live streams of a device.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DeviceLiveCaps {
    /// Streams.
    #[serde(default)]
    pub streams: Vec<WireStream>,
}

/// One stream of a device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WireStream {
    /// `main`, `sub` or a device-specific name.
    pub name: String,
    /// Codec.
    pub codec: WireCodec,
    /// Width in pixels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    /// Height in pixels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
}

/// Video codec.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum WireCodec {
    /// H.264.
    H264,
    /// H.265.
    H265,
    /// Motion JPEG.
    Mjpeg,
}

/// `devices.changed` notification.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct DevicesChanged {
    /// Account whose devices changed, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
    /// New devices.
    #[serde(default)]
    pub added: Vec<WireDevice>,
    /// Changed devices.
    #[serde(default)]
    pub updated: Vec<WireDevice>,
    /// Removed device ids.
    #[serde(default)]
    pub removed: Vec<String>,
}

// ---- Streams (bp §7) --------------------------------------------------------------------

/// `stream.open` params.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct StreamOpenParams {
    /// Device id.
    pub device_id: String,
    /// Stream name.
    pub stream: String,
    /// Descriptor kinds the core can play, best first.
    pub prefer: Vec<StreamKind>,
    /// Named pipe the core created for `kind: "pipe"` (bp §7.3); absent when `prefer` has
    /// no `pipe`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pipe_name: Option<String>,
    /// Optional per-device encryption key / verification code (bp §7.1, §11).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<SecretValue>,
}

/// Stream descriptor kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum StreamKind {
    /// RTSP over TCP [v1].
    #[serde(rename = "rtsp")]
    Rtsp,
    /// HLS [reserved].
    #[serde(rename = "hls")]
    Hls,
    /// HTTP-FLV [reserved].
    #[serde(rename = "flv")]
    Flv,
    /// WebRTC WHEP [reserved].
    #[serde(rename = "webrtc-whep")]
    WebrtcWhep,
    /// Named pipe created by the core; framed access units (bp §7.3).
    #[serde(rename = "pipe")]
    Pipe,
}

/// `stream.open` result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct StreamOpenResult {
    /// Session id.
    pub session_id: String,
    /// Descriptor kind, one of `prefer`.
    pub kind: StreamKind,
    /// URL without userinfo or secret query values.
    pub url: String,
    /// Credentials for `url`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth: Option<WireAuth>,
    /// Codec.
    pub codec: WireCodec,
    /// Reopen before this time (RFC 3339).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
}

/// Credentials for a descriptor URL: `{username?, credentialRef}` or `{username?, secret}`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct WireAuth {
    /// User name; not a secret.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    /// Short-lived secret, kept in memory only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret: Option<SecretValue>,
    /// Reference to a secret the core holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential_ref: Option<String>,
}

/// `stream.close` params.
pub type StreamCloseParams = SessionParams;

/// `stream.keepalive` result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct KeepaliveResult {
    /// New expiry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
}

/// `stream.ended` notification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct StreamEnded {
    /// Session id.
    pub session_id: String,
    /// `expired`, `offline`, `kicked` or `error`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Detail for logs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

// ---- PTZ (bp §8) ------------------------------------------------------------------------

fn default_timeout_ms() -> u64 {
    1000
}

/// `ptz.move` params. Velocities are in `[-1, 1]`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PtzMoveParams {
    /// Device id.
    pub device_id: String,
    /// Pan velocity.
    #[serde(default)]
    pub pan: f64,
    /// Tilt velocity.
    #[serde(default)]
    pub tilt: f64,
    /// Zoom velocity.
    #[serde(default)]
    pub zoom: f64,
    /// Stop after this many ms without a new `ptz.move`.
    #[serde(default = "default_timeout_ms")]
    pub timeout_ms: u64,
}

/// `ptz.stop` params.
pub type PtzStopParams = DeviceIdParams;

/// `ptz.point` params (bp §8, v1.2). Coordinates are normalized to `[0, 1]`, with
/// `(0, 0)` at top-left and `(1, 1)` at bottom-right of the video image.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PtzPointParams {
    /// Device id.
    pub device_id: String,
    /// Horizontal image coordinate in `[0, 1]` (left to right).
    pub x: f64,
    /// Vertical image coordinate in `[0, 1]` (top to bottom).
    pub y: f64,
}

/// `ptz.presets.list` params.
pub type PresetsListParams = DeviceIdParams;

/// `ptz.presets.list` result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PresetsList {
    /// Presets.
    pub presets: Vec<WirePreset>,
}

/// One PTZ preset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WirePreset {
    /// Preset id.
    pub id: String,
    /// Name.
    pub name: String,
}

/// `ptz.presets.goto` (and `ptz.presets.remove`) params.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PresetGoto {
    /// Device id.
    pub device_id: String,
    /// Preset id.
    pub preset_id: String,
}

/// `ptz.presets.set` params (optional; bridges without it answer −32010).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PresetSetParams {
    /// Device id.
    pub device_id: String,
    /// Preset to overwrite.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset_id: Option<String>,
    /// Name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// `ptz.presets.set` result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PresetSetResult {
    /// Preset id.
    pub preset_id: String,
}

/// `ptz.presets.rename` params (optional; bridges without it answer −32010).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PresetRenameParams {
    /// Device id.
    pub device_id: String,
    /// Preset id.
    pub preset_id: String,
    /// New display name.
    pub name: String,
}

/// `$/fake.ptzState` notification (fake bridge only).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct FakePtzState {
    /// Device id.
    pub device_id: String,
    /// Whether the fake camera is moving.
    pub moving: bool,
    /// RFC 3339 time of the change.
    pub at: String,
}

// ---- Snapshot (bp §8) -------------------------------------------------------------------

/// `snapshot.get` params.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotGetParams {
    /// Device id.
    pub device_id: String,
    /// Maximum width in pixels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_width: Option<u32>,
}

/// `snapshot.get` result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum SnapshotGetResult {
    /// Image inline.
    Inline {
        /// MIME type.
        mime: String,
        /// Base64 image, at most 2 MB decoded.
        data: String,
    },
    /// Image at a URL.
    Url {
        /// MIME type.
        mime: String,
        /// URL without userinfo.
        url: String,
        /// Credentials for `url`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        auth: Option<WireAuth>,
    },
}

// ---- Playback (bp §8) -------------------------------------------------------------------

/// `playback.list` params.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackListParams {
    /// Device id.
    pub device_id: String,
    /// Start of query window (RFC 3339).
    pub from: String,
    /// End of query window (RFC 3339).
    pub to: String,
    /// Storage source (`sd` or `cloud`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

/// One recorded time span in a `playback.list` result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackSegmentWire {
    /// Start of segment (RFC 3339).
    pub from: String,
    /// End of segment (RFC 3339).
    pub to: String,
}

/// `playback.list` result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackListResult {
    /// Recorded segments in the requested window.
    pub segments: Vec<PlaybackSegmentWire>,
}

/// `playback.open` params.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackOpenParams {
    /// Device id.
    pub device_id: String,
    /// Start of playback range (RFC 3339).
    pub from: String,
    /// End of playback range (RFC 3339).
    pub to: String,
    /// Storage source (`sd` or `cloud`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// Descriptor kinds the core can play, best first.
    #[serde(default)]
    pub prefer: Vec<StreamKind>,
    /// Named pipe the core created for `kind: "pipe"` (bp §7.3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pipe_name: Option<String>,
    /// Optional per-device encryption key / verification code (bp §7.1, §11).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<SecretValue>,
}

// ---- Events (bp §8, v1.1, ADR-0016) --------------------------------------------------------

/// `events.subscribe` params.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct EventsSubscribeParams {
    /// Devices.
    pub device_ids: Vec<String>,
    /// Event kinds (`"motion"`, `"person"`, `"vehicle"`, `"sound"`, `"doorbell"`, or any
    /// other vendor string); empty means every kind the device reports.
    #[serde(default)]
    pub kinds: Vec<String>,
}

/// `events.subscribe` result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SubscriptionParams {
    /// Subscription id.
    pub subscription_id: String,
}

/// `events.unsubscribe` params.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct EventsUnsubscribeParams {
    /// Subscription id.
    pub subscription_id: String,
}

/// One alarm, shared by `event.alarm`, `events.list` and the fixture (bp §8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct WireAlarm {
    /// Alarm id, unique and stable per device for dedup.
    pub id: String,
    /// Device id.
    pub device_id: String,
    /// Event kind (bp §5).
    pub kind: String,
    /// RFC 3339 time.
    pub at: String,
    /// Whether `events.picture` has a still for this alarm.
    #[serde(default)]
    pub has_picture: bool,
}

/// `event.alarm` notification (bridge → core).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct EventAlarm {
    /// Subscription id from `events.subscribe`.
    pub subscription_id: String,
    /// The alarm.
    pub alarm: WireAlarm,
}

/// `events.list` params.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct EventsListParams {
    /// Device id.
    pub device_id: String,
    /// Page size, newest first.
    pub limit: u32,
    /// Only alarms strictly older than this (RFC 3339); absent for the newest page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    /// Range query (optional, ADR-0037): only alarms at or after this time (RFC 3339).
    /// A bridge that supports it reads the cloud's alarm list for the range instead of its
    /// cache, so alarms from before the core started are included; `before` then bounds the
    /// range's end (default: one day after `after`). A bridge that ignores it answers as
    /// before, and the core filters the reply by time itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
}

/// `events.list` result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct EventsListResult {
    /// Alarms, newest first.
    pub alarms: Vec<WireAlarm>,
}

/// `events.picture` params.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct EventsPictureParams {
    /// Device id.
    pub device_id: String,
    /// Alarm id.
    pub alarm_id: String,
    /// Optional per-device encryption key / verification code (bp §8, §11).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<SecretValue>,
}

// ---- Settings (bp §8, v1.2) ----------------------------------------------------------------

/// A device setting `settings.get` / `settings.set` reads or changes. A closed set: a new
/// setting is a new member and a protocol MINOR.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum SettingKey {
    /// Privacy mode; a switch.
    Privacy,
    /// Siren; a switch.
    Siren,
    /// Alarm light; a switch.
    AlarmLight,
    /// Image flip; a switch.
    ImageFlip,
    /// Night vision; a mode such as `smart`, `color`, `ir`, `off`.
    NightVision,
    /// Detection sensitivity; a level from 1 to 6.
    DetectionSensitivity,
    /// Human detection; a switch.
    HumanDetection,
    /// Vehicle detection; a switch.
    VehicleDetection,
    /// Defence mode; a mode such as `home`, `away`, `sleep`, `off`.
    DefenceMode,
    /// Auto tracking; a switch.
    Tracking,
    /// Status LED; a switch.
    StatusLed,
    /// Alert detection area; an area (v1.3).
    DetectionArea,
}

/// The value type a [`SettingKey`] takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingType {
    /// `true` / `false`.
    Switch,
    /// A non-negative integer.
    Level,
    /// A short string from a vendor list.
    Mode,
    /// A [`DetectionAreaValue`] object.
    Area,
}

impl SettingKey {
    /// The value type this key takes.
    #[must_use]
    pub fn value_type(self) -> SettingType {
        match self {
            Self::NightVision | Self::DefenceMode => SettingType::Mode,
            Self::DetectionSensitivity => SettingType::Level,
            Self::DetectionArea => SettingType::Area,
            Self::Privacy
            | Self::Siren
            | Self::AlarmLight
            | Self::ImageFlip
            | Self::HumanDetection
            | Self::VehicleDetection
            | Self::Tracking
            | Self::StatusLed => SettingType::Switch,
        }
    }

    /// Whether `caps` advertises this setting.
    #[must_use]
    pub fn supported_by(self, caps: &ControlCaps) -> bool {
        match self {
            Self::Privacy => caps.privacy,
            Self::Siren => caps.siren,
            Self::AlarmLight => caps.alarm_light,
            Self::ImageFlip => caps.image_flip,
            Self::NightVision => caps.night_vision,
            Self::DetectionSensitivity => caps.detection_sensitivity,
            Self::HumanDetection => caps.human_detection,
            Self::VehicleDetection => caps.vehicle_detection,
            Self::DefenceMode => caps.defence_mode,
            Self::Tracking => caps.tracking,
            Self::StatusLed => caps.device_settings.as_ref().is_some_and(|d| d.status_led),
            Self::DetectionArea => caps.detection_area,
        }
    }
}

/// A setting value. Its JSON type picks the variant: boolean, integer, string or object.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum SettingValue {
    /// A switch.
    Switch(bool),
    /// A level.
    Level(u32),
    /// A mode.
    Mode(String),
    /// A detection area (v1.3).
    Area(DetectionAreaValue),
}

/// Largest number of rows or columns in a [`DetectionAreaValue`]. Equal to core's
/// `camdeck_core::area::AREA_MAX_DIM` (proto cannot depend on core; a host test ties both).
pub const AREA_MAX_DIM: u8 = 64;

/// Which detector a detection area feeds (v1.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum AreaKind {
    /// Pixel-change (motion) detection.
    Motion,
    /// Human (person) detection.
    Human,
}

/// The `detectionArea` setting value (bp §8.1, v1.3): a `rows` x `cols` grid over the
/// picture, row 0 at the top and column 0 at the left.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct DetectionAreaValue {
    /// The detector this area feeds.
    pub kind: AreaKind,
    /// Grid rows, 1 to 64.
    pub rows: u8,
    /// Grid columns, 1 to 64.
    pub cols: u8,
    /// `rows * cols` characters of `0` (ignored) or `1` (watched), row-major.
    pub cells: String,
}

impl DetectionAreaValue {
    /// Whether the size is in range and `cells` has exactly `rows * cols` `0`/`1` characters.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        (1..=AREA_MAX_DIM).contains(&self.rows)
            && (1..=AREA_MAX_DIM).contains(&self.cols)
            && self.cells.len() == usize::from(self.rows) * usize::from(self.cols)
            && self.cells.bytes().all(|b| b == b'0' || b == b'1')
    }

    /// Builds an area from one integer per row where the leftmost column is the highest
    /// of the `cols` low bits (Hikvision/Dahua style). `None` when `cols > 32`, the size is
    /// out of range or `masks.len() != rows`. Bits above `cols` are ignored.
    #[must_use]
    pub fn from_row_masks(kind: AreaKind, rows: u8, cols: u8, masks: &[u32]) -> Option<Self> {
        if cols > 32 || masks.len() != usize::from(rows) {
            return None;
        }
        let mut cells = String::with_capacity(usize::from(rows) * usize::from(cols));
        for m in masks {
            for c in 0..cols {
                let bit = u32::from(cols - 1 - c);
                cells.push(if m >> bit & 1 == 1 { '1' } else { '0' });
            }
        }
        let v = Self {
            kind,
            rows,
            cols,
            cells,
        };
        v.is_valid().then_some(v)
    }

    /// The inverse of [`Self::from_row_masks`]. `None` when invalid or `cols > 32`.
    #[must_use]
    pub fn to_row_masks(&self) -> Option<Vec<u32>> {
        if !self.is_valid() || self.cols > 32 {
            return None;
        }
        let cols = usize::from(self.cols);
        Some(
            self.cells
                .as_bytes()
                .chunks(cols)
                .map(|row| {
                    row.iter()
                        .fold(0u32, |acc, &b| (acc << 1) | u32::from(b == b'1'))
                })
                .collect(),
        )
    }
}

impl SettingValue {
    /// This value's type.
    #[must_use]
    pub fn value_type(&self) -> SettingType {
        match self {
            Self::Switch(_) => SettingType::Switch,
            Self::Level(_) => SettingType::Level,
            Self::Mode(_) => SettingType::Mode,
            Self::Area(_) => SettingType::Area,
        }
    }
}

/// `settings.get` params.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SettingsGetParams {
    /// Device id.
    pub device_id: String,
    /// The setting.
    pub key: SettingKey,
}

/// `settings.set` params.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SettingsSetParams {
    /// Device id.
    pub device_id: String,
    /// The setting.
    pub key: SettingKey,
    /// The value; its type must match [`SettingKey::value_type`].
    pub value: SettingValue,
}

/// `settings.get` and `settings.set` result: the value now in effect.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SettingResult {
    /// The setting.
    pub key: SettingKey,
    /// The value now in effect.
    pub value: SettingValue,
    /// The change was made, but the bridge could not confirm how the camera reads what it
    /// wrote. A UI may show a non-blocking hint. Absent means confirmed. Legacy: no bridge
    /// sets it now, since the EZVIZ packed area layout it was added for is confirmed.
    #[serde(default, skip_serializing_if = "is_false")]
    pub unverified: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn wire_names_match_bridge_protocol() {
        let v = serde_json::to_value(SnapshotGetResult::Inline {
            mime: "image/jpeg".into(),
            data: "AA==".into(),
        })
        .unwrap();
        assert!(v.get("data").is_some() && v.get("dataBase64").is_none());
        let u: CredentialsUpdated = serde_json::from_str(
            r#"{"accountId":"a","credentials":{"token":{"secret":"FAKE-TOKEN"}}}"#,
        )
        .unwrap();
        assert!(u.r#ref.is_none() && u.credentials.contains_key("token"));
    }

    #[test]
    fn unknown_fields_are_ignored() {
        let r: StreamOpenResult = serde_json::from_str(
            r#"{"sessionId":"s","kind":"rtsp","url":"rtsp://h/x","codec":"h264","extra":1}"#,
        )
        .unwrap();
        assert_eq!(r.session_id, "s");
    }

    #[test]
    fn secret_value_debug_redacted() {
        assert!(
            !format!(
                "{:?}",
                SecretValue {
                    secret: "FAKE-TOKEN".into()
                }
            )
            .contains("FAKE")
        );
    }

    #[test]
    fn device_audio_caps_round_trip_and_default_to_absent() {
        let with: DeviceCapabilities =
            serde_json::from_str(r#"{"audio":{"listen":true,"talk":false}}"#).unwrap();
        assert_eq!(
            with.audio,
            Some(AudioCaps {
                listen: true,
                talk: false
            })
        );
        let v = serde_json::to_value(&with).unwrap();
        assert_eq!(
            v["audio"],
            serde_json::json!({"listen": true, "talk": false})
        );
        // A 1.0 bridge sends no `audio`; it stays absent and is not serialized back.
        let old: DeviceCapabilities = serde_json::from_str(r#"{"snapshot":false}"#).unwrap();
        assert_eq!(old.audio, None);
        assert!(serde_json::to_value(&old).unwrap().get("audio").is_none());
        // A missing flag inside `audio` means false.
        let partial: DeviceCapabilities =
            serde_json::from_str(r#"{"audio":{"listen":true}}"#).unwrap();
        assert_eq!(
            partial.audio,
            Some(AudioCaps {
                listen: true,
                talk: false
            })
        );
    }

    #[test]
    fn preset_names_flag_round_trips_and_is_left_out_when_false() {
        let d: DeviceCapabilities =
            serde_json::from_str(r#"{"ptz":{"continuous":true,"presetNames":true}}"#).unwrap();
        let ptz = d.ptz.clone().unwrap();
        assert!(ptz.preset_names && !ptz.presets);
        let v = serde_json::to_value(&d).unwrap();
        assert_eq!(v["ptz"]["presetNames"], true);
        // Absent means false, and false is not written, so a 1.2 receiver sees no change.
        let off: DeviceCapabilities =
            serde_json::from_str(r#"{"ptz":{"continuous":true,"presets":true}}"#).unwrap();
        assert!(off.ptz.as_ref().is_some_and(|p| !p.preset_names));
        let v = serde_json::to_value(&off).unwrap();
        assert!(v["ptz"].get("presetNames").is_none());
    }

    #[test]
    fn capability_v2_flags_parse_and_unknown_flags_are_ignored() {
        let d: DeviceCapabilities = serde_json::from_str(
            r#"{"ptz":{"continuous":true,"tapToPoint":true},"privacy":true,"siren":true,
            "nightVision":true,"deviceSettings":{"reboot":true,"statusLed":true},
            "clipExport":true,"hologram":true}"#,
        )
        .unwrap();
        assert!(d.ptz.as_ref().is_some_and(|p| p.tap_to_point && !p.presets));
        assert!(d.controls.privacy && d.controls.siren && d.controls.night_vision);
        assert!(d.controls.clip_export && !d.controls.tracking);
        let ds = d.controls.device_settings.clone().unwrap();
        assert!(ds.reboot && ds.status_led && !ds.storage);
        let v = serde_json::to_value(&d).unwrap();
        assert_eq!(v["privacy"], true);
        assert_eq!(v["ptz"]["tapToPoint"], true);
        assert!(v.get("hologram").is_none() && v.get("tracking").is_none());
        // A 1.1 device without v2 flags serializes exactly as before.
        let old: DeviceCapabilities =
            serde_json::from_str(r#"{"ptz":{"continuous":true},"snapshot":true}"#).unwrap();
        assert_eq!(old.controls, ControlCaps::default());
        assert_eq!(
            serde_json::to_value(&old).unwrap(),
            serde_json::json!({"ptz":{"continuous":true,"presets":false,"absolute":false,
                "relative":false},"snapshot":true})
        );
        let b: BridgeCapabilities =
            serde_json::from_str(r#"{"snapshot":true,"defenceMode":true}"#).unwrap();
        assert!(b.controls.defence_mode);
    }

    #[test]
    fn settings_values_are_typed_by_json_type() {
        let p: SettingsSetParams =
            serde_json::from_str(r#"{"deviceId":"x:1","key":"detectionSensitivity","value":3}"#)
                .unwrap();
        assert_eq!(p.key, SettingKey::DetectionSensitivity);
        assert_eq!(p.value, SettingValue::Level(3));
        assert_eq!(p.value.value_type(), p.key.value_type());
        let s: SettingResult = serde_json::from_str(r#"{"key":"privacy","value":true}"#).unwrap();
        assert_eq!(s.value, SettingValue::Switch(true));
        assert!(!s.unverified, "absent means confirmed");
        assert_eq!(
            serde_json::to_value(&s).unwrap(),
            serde_json::json!({"key":"privacy","value":true}),
            "a confirmed result keeps the 1.2 wire shape"
        );
        let u: SettingResult =
            serde_json::from_str(r#"{"key":"privacy","value":true,"unverified":true}"#).unwrap();
        assert!(u.unverified);
        let m: SettingResult =
            serde_json::from_str(r#"{"key":"nightVision","value":"auto"}"#).unwrap();
        assert_eq!(m.value, SettingValue::Mode("auto".into()));
        assert_eq!(SettingKey::NightVision.value_type(), SettingType::Mode);
        assert_eq!(
            serde_json::to_value(SettingKey::StatusLed).unwrap(),
            serde_json::json!("statusLed")
        );
        // The key set is closed.
        assert!(serde_json::from_str::<SettingKey>(r#""warpDrive""#).is_err());
    }

    #[test]
    fn setting_keys_map_to_capability_flags() {
        let caps = ControlCaps {
            siren: true,
            device_settings: Some(DeviceSettingsCaps {
                status_led: true,
                ..DeviceSettingsCaps::default()
            }),
            ..ControlCaps::default()
        };
        assert!(SettingKey::Siren.supported_by(&caps));
        assert!(SettingKey::StatusLed.supported_by(&caps));
        assert!(!SettingKey::Privacy.supported_by(&caps));
    }

    #[test]
    fn event_alarm_round_trips_camel_case() {
        let json = r#"{"subscriptionId":"sub-1","alarm":{"id":"a-1","deviceId":"ezviz:CAM-1",
            "kind":"person","at":"2026-11-24T10:00:00Z","hasPicture":true}}"#;
        let e: EventAlarm = serde_json::from_str(json).unwrap();
        assert_eq!(e.alarm.kind, "person");
        assert!(e.alarm.has_picture);
        let back = serde_json::to_value(&e).unwrap();
        assert_eq!(back["alarm"]["hasPicture"], true);
        assert_eq!(back["alarm"]["deviceId"], "ezviz:CAM-1");
    }

    #[test]
    fn preset_rename_params_round_trips_camel_case() {
        let params = PresetRenameParams {
            device_id: "ezviz:CAM-1".into(),
            preset_id: "3".into(),
            name: "Front gate".into(),
        };
        let value = serde_json::to_value(&params).unwrap();
        assert_eq!(
            value,
            serde_json::json!({
                "deviceId": "ezviz:CAM-1",
                "presetId": "3",
                "name": "Front gate"
            })
        );
        let back: PresetRenameParams = serde_json::from_value(value).unwrap();
        assert_eq!(back, params);
    }

    #[test]
    fn bp_examples_parse() {
        let r: InitializeResult = serde_json::from_str(
            r#"{"protocolVersion":"1.0","bridge":{"id":"fake","name":"F","version":"1.0.0"},
            "capabilities":{"account":{"loginFlows":["user_input"],"multiAccount":false},
            "devices":{"list":true,"changeNotifications":true},"live":{"kinds":["rtsp"]},
            "ptz":{"continuous":true,"presets":true,"absolute":false,"relative":false},
            "snapshot":true,"audio":{"listen":false,"talk":false},
            "playback":{"sd":false,"cloud":false},"events":{"kinds":["motion"]}}}"#,
        )
        .unwrap();
        assert!(r.capabilities.snapshot);
        let p: InitializeParams = serde_json::from_str(r#"{"protocolVersions":["1.0"]}"#).unwrap();
        assert_eq!(p.protocol_versions, ["1.0"]);
        let d: WireDevice = serde_json::from_str(
            r#"{"id":"fake:CAM-0001","accountId":"acc-1","name":"Fake camera 1",
            "manufacturer":"Fake","model":"FK-1","firmware":"1.0","online":true,
            "capabilities":{"live":{"streams":[{"name":"main","codec":"h265","width":2560,"height":1440}]},
            "ptz":{"continuous":true,"presets":true},"snapshot":true,"events":{"kinds":["motion"]}}}"#,
        )
        .unwrap();
        assert_eq!(
            d.capabilities.live.unwrap().streams[0].codec,
            WireCodec::H265
        );
        let s: LoginStep = serde_json::from_str(
            r#"{"loginId":"l1","step":"user_input","fields":[{"name":"password","label":"Password","kind":"secret"}],"error":null}"#,
        )
        .unwrap();
        assert!(matches!(s, LoginStep::UserInput { ref login_id, .. } if login_id == "l1"));
        let c = serde_json::to_value(LoginStep::Complete {
            login_id: "l1".into(),
            account_id: "acc-1".into(),
            display_name: None,
            credentials: BTreeMap::new(),
        })
        .unwrap();
        assert_eq!(c["step"], "complete");
        assert_eq!(c["accountId"], "acc-1");
        let sub: LoginSubmitParams = serde_json::from_str(
            r#"{"loginId":"l1","values":{"username":"u","password":{"secret":"FAKE-CODE-123"}}}"#,
        )
        .unwrap();
        assert_eq!(sub.values["username"], LoginValue::Text("u".into()));
        assert!(matches!(sub.values["password"], LoginValue::Secret(_)));
        let st: AccountState =
            serde_json::from_str(r#"{"accountId":"a","state":"TRANSIENT_DISCONNECT"}"#).unwrap();
        assert_eq!(st.state, AccountStateKind::TransientDisconnect);
        let m: PtzMoveParams =
            serde_json::from_str(r#"{"deviceId":"d","pan":0.5,"tilt":0,"zoom":0}"#).unwrap();
        assert_eq!(m.timeout_ms, 1000);
        let k = serde_json::to_value(StreamKind::WebrtcWhep).unwrap();
        assert_eq!(k, "webrtc-whep");
        assert_eq!(serde_json::to_string(&Empty {}).unwrap(), "{}");
    }

    /// BR-06: every result in the bp §14 transcript must parse as its typed result.
    #[test]
    fn bp_transcript_results_parse() {
        let doc = include_str!("../../../../docs/bridge-protocol.md");
        let result_of = |needle: &str| -> Value {
            let line = doc
                .lines()
                .find(|l| l.contains(needle))
                .unwrap_or_else(|| panic!("no transcript line with {needle}"));
            let json = line.trim_start_matches(|c: char| !c.is_ascii() || c == ' ');
            serde_json::from_str::<Value>(json).unwrap()["result"].take()
        };
        let devices = result_of(r#""id":3,"result":{"devices""#);
        serde_json::from_value::<DevicesList>(devices).unwrap();
    }

    #[test]
    fn playback_and_stream_key_wire_shapes() {
        let open_no_key = StreamOpenParams {
            device_id: "ezviz:CAM1".into(),
            stream: "main".into(),
            prefer: vec![StreamKind::Pipe],
            pipe_name: None,
            key: None,
        };
        let v = serde_json::to_value(&open_no_key).unwrap();
        assert!(v.get("key").is_none());

        let pb_list: PlaybackListParams = serde_json::from_str(
            r#"{"deviceId":"ezviz:CAM1","from":"2026-11-23T00:00:00Z","to":"2026-11-24T00:00:00Z","source":"sd"}"#,
        )
        .unwrap();
        assert_eq!(pb_list.device_id, "ezviz:CAM1");
        assert_eq!(pb_list.source.as_deref(), Some("sd"));

        let pb_res: PlaybackListResult = serde_json::from_str(
            r#"{"segments":[{"from":"2026-11-23T01:00:00Z","to":"2026-11-23T02:00:00Z"}]}"#,
        )
        .unwrap();
        assert_eq!(pb_res.segments.len(), 1);

        let pb_open = PlaybackOpenParams {
            device_id: "ezviz:CAM1".into(),
            from: "2026-11-23T01:00:00Z".into(),
            to: "2026-11-23T02:00:00Z".into(),
            source: Some("sd".into()),
            prefer: vec![StreamKind::Pipe],
            pipe_name: Some(r"\\.\pipe\camdeck-ezviz-00".into()),
            key: Some(SecretValue {
                secret: "FAKE-KEY".into(),
            }),
        };
        let j = serde_json::to_value(&pb_open).unwrap();
        assert_eq!(j["deviceId"], "ezviz:CAM1");
        assert_eq!(j["key"]["secret"], "FAKE-KEY");
        assert!(!format!("{pb_open:?}").contains("FAKE-KEY"));
    }

    #[test]
    fn features_are_negotiated_and_absent_means_none() {
        let offered = ["settings", "later", "settings"];
        assert_eq!(negotiate_features(&offered, &["settings"]), ["settings"]);
        assert!(negotiate_features(&offered, &[]).is_empty());
        assert!(negotiate_features::<&str>(&[], &["settings"]).is_empty());

        let p: InitializeParams = serde_json::from_str(r#"{"protocolVersions":["1.1"]}"#).unwrap();
        assert!(p.features.is_empty(), "a 1.1 core offers none");
        let j = serde_json::to_value(&p).unwrap();
        assert!(j.get("features").is_none(), "an empty list is not sent");

        let r: InitializeResult = serde_json::from_str(
            r#"{"protocolVersion":"1.2","bridge":{"id":"x","name":"X","version":"1"},"features":["settings"]}"#,
        )
        .unwrap();
        assert_eq!(r.features, ["settings"]);
    }

    #[test]
    fn ptz_point_params_round_trip() {
        let p = PtzPointParams {
            device_id: "ezviz:FAKE0001".into(),
            x: 0.25,
            y: 0.75,
        };
        let v = serde_json::to_value(&p).unwrap();
        assert_eq!(
            v,
            serde_json::json!({"deviceId": "ezviz:FAKE0001", "x": 0.25, "y": 0.75})
        );
        let back: PtzPointParams = serde_json::from_value(v).unwrap();
        assert_eq!(back, p);
    }

    #[test]
    fn detection_area_value_wire_shape_and_validation() {
        let v: SettingValue =
            serde_json::from_str(r#"{"kind":"motion","rows":2,"cols":3,"cells":"110001"}"#)
                .unwrap();
        let SettingValue::Area(a) = &v else {
            panic!("an object is an area");
        };
        assert!(a.is_valid());
        assert_eq!(v.value_type(), SettingType::Area);
        assert_eq!(SettingKey::DetectionArea.value_type(), SettingType::Area);
        let back = serde_json::to_value(&v).unwrap();
        assert_eq!(back["kind"], "motion");
        let key: SettingKey = serde_json::from_str(r#""detectionArea""#).unwrap();
        assert_eq!(key, SettingKey::DetectionArea);

        let bad = |rows, cols, cells: &str| DetectionAreaValue {
            kind: AreaKind::Human,
            rows,
            cols,
            cells: cells.into(),
        };
        assert!(!bad(0, 1, "").is_valid());
        assert!(!bad(65, 1, &"0".repeat(65)).is_valid());
        assert!(!bad(1, 2, "1").is_valid());
        assert!(!bad(1, 2, "12").is_valid());
        assert!(bad(1, 2, "01").is_valid());
        assert!(
            serde_json::from_str::<SettingValue>(r#"{"kind":"car","rows":1,"cols":1,"cells":"1"}"#)
                .is_err()
        );
    }

    #[test]
    fn detection_area_flag_gates_the_key() {
        let mut caps = ControlCaps::default();
        assert!(!SettingKey::DetectionArea.supported_by(&caps));
        assert!(
            serde_json::to_value(&caps)
                .unwrap()
                .get("detectionArea")
                .is_none()
        );
        caps.detection_area = true;
        assert!(SettingKey::DetectionArea.supported_by(&caps));
        assert_eq!(serde_json::to_value(&caps).unwrap()["detectionArea"], true);
    }

    #[test]
    fn row_masks_put_the_left_column_in_the_high_bit() {
        // 22 columns: 0x3FFFFF is a full row; 0x200000 is only the leftmost cell.
        let a =
            DetectionAreaValue::from_row_masks(AreaKind::Motion, 2, 22, &[0x3F_FFFF, 0x20_0000])
                .unwrap();
        assert_eq!(&a.cells[..22], "1".repeat(22));
        assert_eq!(&a.cells[22..], format!("1{}", "0".repeat(21)));
        assert_eq!(a.to_row_masks().unwrap(), vec![0x3F_FFFF, 0x20_0000]);
        // Bits above the column count are ignored.
        let b = DetectionAreaValue::from_row_masks(AreaKind::Motion, 1, 2, &[0xFFFF_FFFE]).unwrap();
        assert_eq!(b.cells, "10");
        assert!(DetectionAreaValue::from_row_masks(AreaKind::Motion, 2, 22, &[1]).is_none());
        assert!(DetectionAreaValue::from_row_masks(AreaKind::Motion, 1, 33, &[1]).is_none());
    }
}
