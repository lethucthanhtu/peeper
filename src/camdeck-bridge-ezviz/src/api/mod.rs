//! The EZVIZ cloud as the rest of the bridge sees it.
//!
//! [`CloudApi`] is the seam: `http` talks to the real cloud over TLS, `fake` is an
//! in-memory stand-in used by `--fake` mode and by the tests. Nothing outside this
//! module knows about HTTP.
//!
//! Secrets (`password`, session ids, SMS codes) are `SecretString`, whose `Debug`
//! prints `[REDACTED]`, so the derives below cannot leak them.

use std::collections::BTreeMap;

use camdeck_bridge::proto::codes;
use camdeck_bridge::proto::methods::SecretValue;
use md5::{Digest, Md5};
use secrecy::{ExposeSecret, SecretString};
use serde_json::Value;

mod dns;
pub mod fake;
#[doc(hidden)]
pub mod fuzz_support;
pub mod http;
mod picture_crypto;
mod region;
pub(crate) mod wire;

pub use camdeck_bridge_sdk::BoxFut;
pub use http::install_crypto_provider;

/// Alarms one `unifiedmsg/list` page asks for (recon §3: well inside the documented rate
/// limit). A page this full with no known alarm means older unseen alarms may follow, so the
/// poll pages back.
pub const PAGE_SIZE: usize = 30;

/// Lowest PTZ speed the cloud accepts.
pub const PTZ_SPEED_MIN: u8 = 1;
/// Highest PTZ speed the cloud accepts (pyezvizapi: 1..10, default 5).
pub const PTZ_SPEED_MAX: u8 = 10;

/// Credential key: session id.
const KEY_SESSION_ID: &str = "sessionId";
/// Credential key: refresh session id.
const KEY_REFRESH_SESSION_ID: &str = "refreshSessionId";
/// Credential key: API host the session belongs to.
const KEY_API_DOMAIN: &str = "apiDomain";
/// Credential key: client feature code.
const KEY_FEATURE_CODE: &str = "featureCode";

/// A signed-in cloud session. `Debug` shows only the API host.
#[derive(Clone)]
pub struct Session {
    /// Short-lived session id.
    pub session_id: SecretString,
    /// Token that renews the session.
    pub refresh_session_id: SecretString,
    /// API host this session must be used against.
    pub api_domain: String,
    /// Per-install client id.
    pub feature_code: String,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("api_domain", &self.api_domain)
            .finish_non_exhaustive()
    }
}

impl Session {
    /// The credentials the core stores for this session.
    pub fn to_credentials(&self) -> BTreeMap<String, SecretValue> {
        let secret = |v: &str| SecretValue {
            secret: v.to_string(),
        };
        BTreeMap::from([
            (
                KEY_SESSION_ID.to_string(),
                secret(self.session_id.expose_secret()),
            ),
            (
                KEY_REFRESH_SESSION_ID.to_string(),
                secret(self.refresh_session_id.expose_secret()),
            ),
            (KEY_API_DOMAIN.to_string(), secret(&self.api_domain)),
            (KEY_FEATURE_CODE.to_string(), secret(&self.feature_code)),
        ])
    }

    /// Rebuilds a session from stored credentials. A missing key is [`ApiError::Auth`]:
    /// the user has to sign in again.
    pub fn from_credentials(c: &BTreeMap<String, SecretValue>) -> Result<Session, ApiError> {
        let get = |k: &str| {
            c.get(k)
                .map(|v| v.secret.clone())
                .filter(|v| !v.is_empty())
                .ok_or(ApiError::Auth)
        };
        Ok(Session {
            session_id: SecretString::from(get(KEY_SESSION_ID)?),
            refresh_session_id: SecretString::from(get(KEY_REFRESH_SESSION_ID)?),
            api_domain: get(KEY_API_DOMAIN)?,
            feature_code: get(KEY_FEATURE_CODE)?,
        })
    }
}

/// What the user typed (plus the install's feature code) to sign in. `Debug` shows
/// only the region.
#[derive(Clone)]
pub struct LoginRequest {
    /// E-mail address or phone number.
    pub account: String,
    /// Password.
    pub password: SecretString,
    /// Region hint; `None` or empty lets the cloud pick.
    pub region: Option<String>,
    /// Verification code, once the cloud asked for one.
    pub sms_code: Option<SecretString>,
    /// Answer to the image challenge (CAPTCHA), once the cloud asked for one.
    pub image_code: Option<SecretString>,
    /// Per-install client id.
    pub feature_code: String,
}

impl std::fmt::Debug for LoginRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoginRequest")
            .field("region", &self.region)
            .finish_non_exhaustive()
    }
}

/// Result of a login call.
#[derive(Clone, Debug)]
pub enum LoginOutcome {
    /// Signed in.
    Session(Session),
    /// The cloud wants a verification code first.
    MfaRequired,
}

/// An image challenge from `GET /v3/captcha`. `Debug` shows only the type and size.
#[derive(Clone, PartialEq, Eq)]
pub struct CaptchaImage {
    /// `image/png` or `image/jpeg`.
    pub mime: &'static str,
    /// The image file.
    pub bytes: Vec<u8>,
}

impl std::fmt::Debug for CaptchaImage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CaptchaImage")
            .field("mime", &self.mime)
            .field("len", &self.bytes.len())
            .finish()
    }
}

/// A camera as the cloud lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloudDevice {
    /// Serial number; the vendor device id.
    pub serial: String,
    /// Display name.
    pub name: String,
    /// Model, if known.
    pub model: Option<String>,
    /// Firmware version, if known.
    pub firmware: Option<String>,
    /// Online now.
    pub online: bool,
    /// Supports PTZ.
    pub ptz: bool,
    /// Supports tap-to-point PTZ (`CtrlPTZ3DPosition`).
    pub tap_to_point: bool,
    /// Supports presets.
    pub presets: bool,
    /// LAN address, if the cloud knows one.
    pub local_ip: Option<String>,
    /// Quick controls the cloud says this camera has.
    pub controls: CloudControls,
    /// Wi-Fi signal in percent (pagelist `WIFI.signal`), when the camera is on Wi-Fi.
    pub wifi_signal: Option<u8>,
    /// The camera has an active cloud plan (pagelist `CLOUD.status == 1`; unconfirmed,
    /// see `docs/recon/clips-and-cloud.md`).
    pub cloud_plan: bool,
}

/// One cloud recording, in unix seconds. URLs from the answer are not kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CloudVideo {
    /// Start.
    pub start_unix: i64,
    /// Stop; after `start_unix`.
    pub stop_unix: i64,
}

/// State of one storage card as `queryStorageStatus` reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloudStorageState {
    /// Mounted and usable.
    Normal,
    /// Present but not formatted.
    Unformatted,
    /// Being formatted now.
    Formatting,
    /// Card error or an unknown status code.
    Error,
}

/// One storage card. Capacity fields are optional: the entry shape is not
/// confirmed against a real camera (see docs/recon/device-maintenance.md).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloudStorage {
    /// Card index on the camera.
    pub index: u32,
    /// Vendor name, if any.
    pub name: Option<String>,
    /// Card state.
    pub state: CloudStorageState,
    /// Capacity in bytes, if reported.
    pub total_bytes: Option<u64>,
    /// Free space in bytes, if reported.
    pub free_bytes: Option<u64>,
    /// Format progress in percent while formatting.
    pub format_progress: Option<u8>,
}

/// One on/off switch as the cloud's `SWITCH` list reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CloudSwitch {
    /// Vendor switch type (7 privacy, 21 sleep, 25/650 tracking, 303 alarm light).
    pub kind: u32,
    /// On now.
    pub on: bool,
}

/// Privacy switch types: 7 (privacy) first, 21 (sleep) on firmwares without it.
pub(crate) const PRIVACY: [u32; 2] = [7, 21];
/// Auto-tracking switch types: 650 first, 25 on older firmwares.
pub(crate) const TRACKING: [u32; 2] = [650, 25];
/// Alarm light switch type.
pub(crate) const ALARM_LIGHT: [u32; 1] = [303];
/// Status LED switch type (`DeviceSwitchType.LIGHT = 3`).
pub(crate) const STATUS_LED: [u32; 1] = [3];
/// Infrared light switch type (`INFRARED_LIGHT = 10`).
pub(crate) const IR_SWITCH: u32 = 10;

/// The row for the most preferred of `kinds` that the camera lists.
pub(crate) fn pick(rows: &[CloudSwitch], kinds: &[u32]) -> Option<CloudSwitch> {
    kinds
        .iter()
        .find_map(|k| rows.iter().find(|w| w.kind == *k).copied())
}

/// Parsed `STATUS.optionals.NightVision_Model` configuration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CloudNightVision {
    /// Vendor graphicType: `0` B&W IR, `1` colour, `2` smart, `5` super.
    pub graphic_type: u8,
    /// Fill-light luminance (default 40).
    pub luminance: u32,
    /// Smart night-vision light duration in seconds (default 60).
    pub duration: u32,
}

impl Default for CloudNightVision {
    fn default() -> Self {
        Self {
            graphic_type: 0,
            luminance: 40,
            duration: 60,
        }
    }
}

/// Target `(resource_id, local_index)` for an IoT feature endpoint, e.g. `("Video_1", "1")`.
#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IotFeatureTarget {
    /// Resource identifier under `FEATURE_INFO`, e.g. `"Video"` or `"Video_1"`.
    pub resource_id: String,
    /// Local index (channel), e.g. `"1"`.
    pub local_index: String,
}

impl Default for IotFeatureTarget {
    fn default() -> Self {
        Self {
            resource_id: "Video".to_string(),
            local_index: "1".to_string(),
        }
    }
}

/// Camera configuration fields read from pagelist `STATUS`, `SWITCH` and `FEATURE_INFO`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CloudOptionals {
    /// `STATUS.optionals.NightVision_Model`.
    pub night_vision: Option<CloudNightVision>,
    /// `STATUS.optionals.Alarm_DetectHumanCar.type` (`1` human, `3` image change, `5` PIR).
    pub human_detect_type: Option<i64>,
    /// `STATUS.optionals.Alarm_AdvancedDetect.type` (`2` vehicle/car).
    pub vehicle_detect_type: Option<i64>,
    /// `FEATURE_INFO.*.Video*.SupplementLightMgr.ImageSupplementLightModeSwitchParams.enabled`.
    pub smart_fill_light: Option<bool>,
    /// `FEATURE_INFO.*.Video*.VideoAdjustment.ImageFlip.enabled`.
    pub image_flip_iot: Option<bool>,
    /// Discovered `(resource_id, local_index)` for IoT `ImageFlip` when present in `FEATURE_INFO`.
    pub image_flip_iot_target: Option<IotFeatureTarget>,
    /// `FEATURE_INFO.*.Video*.VideoAdjustment.ImageFlip.imageFlipStyle` when it is one of
    /// `LEFTRIGHT`, `UPDOWN`, `CENTER`, `AUTO`; `None` when absent, empty or unknown.
    pub image_flip_style: Option<String>,
    /// Switch rows from the same pagelist call.
    pub switches: Vec<CloudSwitch>,
}

/// What the cloud says a camera can do beyond video and PTZ. The bridge turns this
/// into capability flags in `controls.rs`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CloudControls {
    /// The camera's switch rows.
    pub switches: Vec<CloudSwitch>,
    /// `supportExt` says it has a siren (keys 7 or 214).
    pub siren: bool,
    /// `supportExt` says it has an alarm light (key 113).
    pub alarm_light: bool,
    /// `supportExt` says it can flip the picture (key 37) or IoT `ImageFlip` is reported.
    pub image_flip: bool,
    /// `supportExt` says it supports sensitivity adjustment (key 61).
    pub detection_sensitivity: bool,
    /// `supportExt` (224/244/302) or `Alarm_DetectHumanCar` reports human detection.
    pub human_detection: bool,
    /// `supportExt` (793) or `Alarm_AdvancedDetect` reports vehicle detection.
    pub vehicle_detection: bool,
    /// `supportExt` (206/274) or `NightVision_Model` reports night vision mode.
    pub night_vision_model: bool,
    /// `supportExt` (48) or IR switch (10) allows turning night vision IR off.
    pub night_vision_off: bool,
    /// `FEATURE_INFO` reports `SupplementLightMgr.ImageSupplementLightModeSwitchParams`.
    pub smart_fill_light: bool,
    /// `FEATURE_INFO` reports `VideoAdjustment.ImageFlip`.
    pub image_flip_iot: bool,
    /// Discovered `(resource_id, local_index)` for IoT `ImageFlip` when present in `FEATURE_INFO`.
    pub image_flip_iot_target: Option<IotFeatureTarget>,
    /// Defence mode: group switchDefenceMode endpoint available.
    pub defence_mode: bool,
    /// Motion detection area editing. No `supportExt` key is known for it, so it
    /// follows motion sensitivity (key 61); see `docs/recon/detection-area.md`.
    pub detection_area: bool,
}

/// A motion detection area as the legacy `queryMotionDetectArea` call returns it:
/// `height` rows of `width` cells, one bitmask per row with the left column in the
/// highest of the `width` bits. A packed area stores the row the other way round (left
/// column in bit 0); the conversion happens in `wire.rs`, so `rows` always has this form.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CloudArea {
    /// Columns.
    pub width: u8,
    /// Rows.
    pub height: u8,
    /// One mask per row, top row first.
    pub rows: Vec<u32>,
    /// How the camera wrote `area`; a write uses the same form.
    pub encoding: AreaEncoding,
}

/// The text form of the `area` field of the legacy motion area calls.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AreaEncoding {
    /// Decimal row masks separated by commas (`"15,0,9"`).
    #[default]
    Decimal,
    /// Base64 of one 4-byte big-endian word per row, the left column in bit 0 (the layout of
    /// the vendor's desktop client, `docs/recon/detection-area.md`).
    Packed,
}

/// A PTZ direction the cloud understands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PtzDirection {
    /// Tilt up.
    Up,
    /// Tilt down.
    Down,
    /// Pan left.
    Left,
    /// Pan right.
    Right,
}

/// Start or stop a PTZ movement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PtzAction {
    /// Begin moving.
    Start,
    /// Stop moving.
    Stop,
}

/// One PTZ preset on a camera.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloudPreset {
    /// Preset index.
    pub index: u32,
    /// Preset name.
    pub name: String,
}

/// One alarm as the cloud's `/v3/unifiedmsg/list` reports it (recon `ezviz-alarms.md` §1.2,
/// §4). `raw_kind` is the vendor sub-type/alert hint, mapped to a wire `EventKind` string by
/// `alarms::classify_kind` (§2); the bridge never guesses the mapping on the HTTP side.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloudAlarm {
    /// Vendor message id; unique per account, used for dedup and as the wire alarm id.
    pub id: String,
    /// Camera serial.
    pub serial: String,
    /// Vendor alarm code (`ext.alarmType`, else `subType`/`alertType`), not yet mapped to a
    /// canonical kind.
    pub raw_kind: String,
    /// The vendor's own title for the alarm ("Human detected"), a fallback hint.
    pub title: Option<String>,
    /// RFC 3339 alarm time.
    pub at: String,
    /// URL of a still picture for this alarm, when the cloud has one.
    pub pic_url: Option<String>,
}

impl CloudAlarm {
    /// The `endTime` to page back from this alarm. The cloud parses `endTime` as a
    /// number (a text value fails with HTTP 400 `NumberFormatException`), so this is
    /// the `msgId` when it is all digits, else the alarm time in epoch milliseconds.
    pub fn page_cursor(&self) -> Option<String> {
        if !self.id.is_empty() && self.id.bytes().all(|b| b.is_ascii_digit()) {
            return Some(self.id.clone());
        }
        let at =
            time::OffsetDateTime::parse(&self.at, &time::format_description::well_known::Rfc3339)
                .ok()?;
        Some((at.unix_timestamp_nanos() / 1_000_000).to_string())
    }
}

/// A still picture for one alarm (`events.picture`, bp §8).
#[derive(Clone, PartialEq, Eq)]
pub struct AlarmPicture {
    /// `image/png` or `image/jpeg`.
    pub mime: &'static str,
    /// The image file, capped at 2 MB (bp §8).
    pub bytes: Vec<u8>,
}

impl std::fmt::Debug for AlarmPicture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AlarmPicture")
            .field("mime", &self.mime)
            .field("len", &self.bytes.len())
            .finish()
    }
}

/// Everything that can go wrong talking to the cloud. Messages never carry a secret.
#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    /// Wrong account or password.
    #[error("account or password rejected")]
    Auth,
    /// A verification code is needed.
    #[error("verification code required")]
    MfaRequired,
    /// The verification code was wrong.
    #[error("verification code rejected")]
    MfaWrong,
    /// The cloud wants an image challenge answered, or the answer given was wrong.
    #[error("image verification required")]
    CaptchaRequired,
    /// The session is no longer valid; refresh it.
    #[error("session expired")]
    SessionExpired,
    /// The cloud could not be reached.
    #[error("cloud unreachable: {0}")]
    Offline(String),
    /// The cloud did not answer in time.
    #[error("cloud timed out")]
    Timeout,
    /// The cloud is throttling this client.
    #[error("rate limited by cloud")]
    RateLimited,
    /// The camera is offline.
    #[error("camera offline")]
    DeviceOffline,
    /// The camera or the cloud does not offer this.
    #[error("not supported by this camera")]
    NotSupported,
    /// A vendor result code with no better mapping.
    #[error("cloud error {code}")]
    Vendor {
        /// Vendor result code.
        code: String,
    },
    /// The cloud answered with something unexpected.
    #[error("unexpected cloud response: {0}")]
    Protocol(String),
    /// The alarm picture is encrypted but no verification code is stored for this device.
    #[error("verification code required to decrypt alarm picture")]
    EncryptionKeyMissing,
    /// The alarm picture decryption failed (wrong verification code or corrupted data).
    #[error("failed to decrypt alarm picture")]
    EncryptionKeyWrong,
}

impl ApiError {
    /// The camdeck-bridge/1 error code for this error.
    pub fn rpc_code(&self) -> i32 {
        match self {
            ApiError::Auth
            | ApiError::MfaWrong
            | ApiError::MfaRequired
            | ApiError::CaptchaRequired
            | ApiError::SessionExpired => codes::AUTH,
            ApiError::Offline(_) | ApiError::DeviceOffline => codes::OFFLINE,
            ApiError::Timeout => codes::TIMEOUT,
            ApiError::RateLimited => codes::RATE_LIMITED,
            ApiError::NotSupported => codes::NOT_SUPPORTED,
            ApiError::Vendor { .. } | ApiError::Protocol(_) => codes::VENDOR,
            ApiError::EncryptionKeyMissing | ApiError::EncryptionKeyWrong => codes::AUTH,
        }
    }
}

/// The calls the bridge makes against the EZVIZ cloud.
pub trait CloudApi: Send + Sync + 'static {
    /// Signs in.
    fn login<'a>(&'a self, req: &'a LoginRequest) -> BoxFut<'a, Result<LoginOutcome, ApiError>>;
    /// Asks the cloud to send a verification code, with `req.image_code` when set.
    fn send_mfa_code<'a>(&'a self, req: &'a LoginRequest) -> BoxFut<'a, Result<(), ApiError>>;
    /// Fetches a new image challenge for `req.account`. Fetching again voids the last one.
    fn captcha<'a>(&'a self, req: &'a LoginRequest) -> BoxFut<'a, Result<CaptchaImage, ApiError>>;
    /// Renews a session.
    fn refresh<'a>(&'a self, s: &'a Session) -> BoxFut<'a, Result<Session, ApiError>>;
    /// Ends a session.
    fn logout<'a>(&'a self, s: &'a Session) -> BoxFut<'a, Result<(), ApiError>>;
    /// Lists the account's cameras.
    fn devices<'a>(&'a self, s: &'a Session) -> BoxFut<'a, Result<Vec<CloudDevice>, ApiError>>;
    /// Starts or stops a PTZ movement; `speed` is in `PTZ_SPEED_MIN..=PTZ_SPEED_MAX`.
    fn ptz<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        dir: PtzDirection,
        action: PtzAction,
        speed: u8,
    ) -> BoxFut<'a, Result<(), ApiError>>;
    /// Centres the camera on normalized frame coordinates `(x, y)` in `0.0..=1.0`.
    fn ptz_point<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        x: f64,
        y: f64,
    ) -> BoxFut<'a, Result<(), ApiError>> {
        let _ = (s, serial, x, y);
        Box::pin(async { Err(ApiError::NotSupported) })
    }
    /// Lists a camera's presets.
    fn presets<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
    ) -> BoxFut<'a, Result<Vec<CloudPreset>, ApiError>>;
    /// Moves a camera to a preset.
    fn goto_preset<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        index: u32,
    ) -> BoxFut<'a, Result<(), ApiError>>;
    /// Saves the camera's current position as a preset and returns its index.
    fn set_preset<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        name: Option<&'a str>,
    ) -> BoxFut<'a, Result<u32, ApiError>> {
        let _ = (s, serial, name);
        Box::pin(async { Err(ApiError::NotSupported) })
    }
    /// Renames a preset.
    fn rename_preset<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        index: u32,
        name: &'a str,
    ) -> BoxFut<'a, Result<(), ApiError>> {
        let _ = (s, serial, index, name);
        Box::pin(async { Err(ApiError::NotSupported) })
    }
    /// Removes a preset.
    fn remove_preset<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        index: u32,
    ) -> BoxFut<'a, Result<(), ApiError>> {
        let _ = (s, serial, index);
        Box::pin(async { Err(ApiError::NotSupported) })
    }
    /// Lists one page of the account's alarms of local day `date` (`YYYYMMDD`),
    /// newest first: from the newest when `end_time` is `None`, else older than the
    /// alarm id `end_time` (the previous page's last id). Recon `ezviz-alarms.md` §1.2.
    fn alarms<'a>(
        &'a self,
        s: &'a Session,
        date: &'a str,
        end_time: Option<&'a str>,
    ) -> BoxFut<'a, Result<Vec<CloudAlarm>, ApiError>>;
    /// Fetches an alarm's still picture, capped at 2 MB (bp §8).
    fn alarm_picture<'a>(
        &'a self,
        s: &'a Session,
        url: &'a str,
        key: Option<SecretValue>,
    ) -> BoxFut<'a, Result<AlarmPicture, ApiError>>;
    /// Reads a camera's switch rows. The control calls default to `NotSupported`.
    fn switches<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
    ) -> BoxFut<'a, Result<Vec<CloudSwitch>, ApiError>> {
        let _ = (s, serial);
        Box::pin(async { Err(ApiError::NotSupported) })
    }
    /// Turns one switch type on or off.
    fn set_switch<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        kind: u32,
        on: bool,
    ) -> BoxFut<'a, Result<(), ApiError>> {
        let _ = (s, serial, kind, on);
        Box::pin(async { Err(ApiError::NotSupported) })
    }
    /// Starts or stops the siren.
    fn siren<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        on: bool,
    ) -> BoxFut<'a, Result<(), ApiError>> {
        let _ = (s, serial, on);
        Box::pin(async { Err(ApiError::NotSupported) })
    }
    /// Flips the picture 180°. The cloud only toggles; it never reports the state.
    fn flip<'a>(&'a self, s: &'a Session, serial: &'a str) -> BoxFut<'a, Result<(), ApiError>> {
        let _ = (s, serial);
        Box::pin(async { Err(ApiError::NotSupported) })
    }
    /// Reads motion detection sensitivity (`1..=6`) via `/v3/devconfig/v1/sensitivity/{serial}/1`.
    fn sensitivity<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
    ) -> BoxFut<'a, Result<u8, ApiError>> {
        let _ = (s, serial);
        Box::pin(async { Err(ApiError::NotSupported) })
    }
    /// Sets motion detection sensitivity (`1..=6`) via `/v3/devconfig/v1/sensitivity/{serial}/1/0/{val}`.
    fn set_sensitivity<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        level: u8,
    ) -> BoxFut<'a, Result<(), ApiError>> {
        let _ = (s, serial, level);
        Box::pin(async { Err(ApiError::NotSupported) })
    }
    /// Reads the motion detection area via `POST /api/device/queryMotionDetectArea`.
    fn motion_area<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
    ) -> BoxFut<'a, Result<CloudArea, ApiError>> {
        let _ = (s, serial);
        Box::pin(async { Err(ApiError::NotSupported) })
    }
    /// Writes the motion detection area (`area` string, same encoding as the read) via
    /// `POST /api/device/configMotionDetectArea`.
    fn set_motion_area<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        area: &'a str,
    ) -> BoxFut<'a, Result<(), ApiError>> {
        let _ = (s, serial, area);
        Box::pin(async { Err(ApiError::NotSupported) })
    }
    /// Reads `STATUS.optionals`, `FEATURE_INFO`, and `SWITCH` for one camera.
    fn optionals<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
    ) -> BoxFut<'a, Result<CloudOptionals, ApiError>> {
        let _ = (s, serial);
        Box::pin(async { Err(ApiError::NotSupported) })
    }
    /// Sets one devconfig key/value pair via `PUT /v3/devconfig/v1/keyValue/{serial}/1/op`.
    fn set_key_value<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        key: &'a str,
        value: &'a str,
    ) -> BoxFut<'a, Result<(), ApiError>> {
        let _ = (s, serial, key, value);
        Box::pin(async { Err(ApiError::NotSupported) })
    }
    /// Sets smart fill light mode via `/v3/iot-feature/feature/{SERIAL}/Video/1/SupplementLightMgr/ImageSupplementLightModeSwitchParams`.
    fn set_smart_fill_light<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        enabled: bool,
    ) -> BoxFut<'a, Result<(), ApiError>> {
        let _ = (s, serial, enabled);
        Box::pin(async { Err(ApiError::NotSupported) })
    }
    /// Sets image flip explicitly via
    /// `/v3/iot-feature/feature/{SERIAL}/{resource_id}/{local_index}/VideoAdjustment/ImageFlip`
    /// (defaulting to `Video` / `1` when `target` is `None`).
    fn set_image_flip_iot<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        enabled: bool,
        target: Option<&'a IotFeatureTarget>,
    ) -> BoxFut<'a, Result<(), ApiError>> {
        let _ = (s, serial, enabled, target);
        Box::pin(async { Err(ApiError::NotSupported) })
    }
    /// Like [`CloudApi::set_image_flip_iot`], also sending the `imageFlipStyle` the IoT schema
    /// requires next to `enabled`. `None` sends `CENTER`. Defaults to ignoring the style.
    fn set_image_flip_iot_styled<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        enabled: bool,
        target: Option<&'a IotFeatureTarget>,
        style: Option<&'a str>,
    ) -> BoxFut<'a, Result<(), ApiError>> {
        let _ = style;
        self.set_image_flip_iot(s, serial, enabled, target)
    }
    /// Switches the defence mode for a device group: 0=off, 1=away, 2=home/sleep.
    fn switch_defence_mode<'a>(
        &'a self,
        s: &'a Session,
        group_id: i64,
        mode: u8,
    ) -> BoxFut<'a, Result<(), ApiError>> {
        let _ = (s, group_id, mode);
        Box::pin(async { Err(ApiError::NotSupported) })
    }
    /// Reads the defence schedule (plan2) for a device.
    fn defence_schedule<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
    ) -> BoxFut<'a, Result<Value, ApiError>> {
        let _ = (s, serial);
        Box::pin(async { Err(ApiError::NotSupported) })
    }
    /// Restarts the camera (`sysOper`, `oper=1`).
    fn reboot<'a>(&'a self, s: &'a Session, serial: &'a str) -> BoxFut<'a, Result<(), ApiError>> {
        let _ = (s, serial);
        Box::pin(async { Err(ApiError::NotSupported) })
    }
    /// Reads the camera's storage cards. An empty list means no card;
    /// [`ApiError::Protocol`] means the reply did not say whether there is one.
    fn storage<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
    ) -> BoxFut<'a, Result<Vec<CloudStorage>, ApiError>> {
        let _ = (s, serial);
        Box::pin(async { Err(ApiError::NotSupported) })
    }
    /// Lists the camera's latest cloud recordings, oldest first.
    fn cloud_videos<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
    ) -> BoxFut<'a, Result<Vec<CloudVideo>, ApiError>> {
        let _ = (s, serial);
        Box::pin(async { Err(ApiError::NotSupported) })
    }
}

/// Stable account id for a login name: `ezv-` plus the first 12 hex characters of the
/// MD5 of the trimmed, lower-cased name. Not a security use of MD5; it only has to be
/// stable and short.
pub fn account_id_for(account: &str) -> String {
    let digest = Md5::digest(account.trim().to_lowercase().as_bytes());
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    format!("ezv-{}", &hex[..12])
}

/// A display form of the login name that does not reveal all of it.
///
/// `name@example.com` becomes `n***@example.com`; a long phone number keeps its first
/// two and last two digits; anything else keeps its first character.
pub fn mask_account(account: &str) -> String {
    let a = account.trim();
    if let Some((local, domain)) = a.split_once('@')
        && let Some(first) = local.chars().next()
    {
        return format!("{first}***@{domain}");
    }
    let chars: Vec<char> = a.chars().collect();
    let phone_like = chars.len() >= 8
        && chars
            .iter()
            .all(|c| c.is_ascii_digit() || *c == '+' || *c == ' ');
    if phone_like {
        let head: String = chars[..2].iter().collect();
        let tail: String = chars[chars.len() - 2..].iter().collect();
        return format!("{head}****{tail}");
    }
    match chars.first() {
        Some(first) => format!("{first}***"),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sw(kind: u32, on: bool) -> CloudSwitch {
        CloudSwitch { kind, on }
    }

    #[test]
    fn the_preferred_switch_type_wins() {
        let rows = [sw(21, true), sw(7, false), sw(25, true)];
        assert_eq!(pick(&rows, &PRIVACY), Some(sw(7, false)));
        assert_eq!(pick(&rows, &TRACKING), Some(sw(25, true)));
        assert_eq!(pick(&rows, &ALARM_LIGHT), None);
    }

    #[test]
    fn account_id_is_pinned() {
        // printf %s fake-user | md5sum
        assert_eq!(account_id_for("fake-user"), "ezv-12b2ace6cd5e");
    }

    #[test]
    fn account_id_ignores_case_and_padding() {
        assert_eq!(account_id_for("  Fake-User "), account_id_for("fake-user"));
        assert_ne!(account_id_for("a"), account_id_for("b"));
    }

    #[test]
    fn mask_account_cases() {
        assert_eq!(mask_account("tu@example.com"), "t***@example.com");
        assert_eq!(mask_account("0912345678"), "09****78");
        assert_eq!(mask_account("fake-user"), "f***");
        assert_eq!(mask_account(""), "");
    }

    fn session() -> Session {
        Session {
            session_id: SecretString::from("sid-secret-1"),
            refresh_session_id: SecretString::from("rsid-secret-2"),
            api_domain: "apiieu.ezvizlife.com".into(),
            feature_code: "feature-code-3".into(),
        }
    }

    #[test]
    fn session_credentials_round_trip() {
        let s = session();
        let back = Session::from_credentials(&s.to_credentials()).unwrap();
        assert_eq!(back.session_id.expose_secret(), "sid-secret-1");
        assert_eq!(back.refresh_session_id.expose_secret(), "rsid-secret-2");
        assert_eq!(back.api_domain, s.api_domain);
        assert_eq!(back.feature_code, s.feature_code);
    }

    #[test]
    fn missing_credential_key_is_auth() {
        let mut c = session().to_credentials();
        c.remove("refreshSessionId");
        assert!(matches!(Session::from_credentials(&c), Err(ApiError::Auth)));
        assert!(matches!(
            Session::from_credentials(&BTreeMap::new()),
            Err(ApiError::Auth)
        ));
    }

    #[test]
    fn session_debug_is_redacted() {
        let text = format!("{:?}", session());
        assert!(!text.contains("sid-secret-1"));
        assert!(!text.contains("rsid-secret-2"));
    }

    #[test]
    fn rpc_codes() {
        assert_eq!(ApiError::Auth.rpc_code(), codes::AUTH);
        assert_eq!(ApiError::MfaWrong.rpc_code(), codes::AUTH);
        assert_eq!(ApiError::CaptchaRequired.rpc_code(), codes::AUTH);
        assert_eq!(ApiError::SessionExpired.rpc_code(), codes::AUTH);
        assert_eq!(ApiError::Offline("x".into()).rpc_code(), codes::OFFLINE);
        assert_eq!(ApiError::DeviceOffline.rpc_code(), codes::OFFLINE);
        assert_eq!(ApiError::Timeout.rpc_code(), codes::TIMEOUT);
        assert_eq!(ApiError::RateLimited.rpc_code(), codes::RATE_LIMITED);
        assert_eq!(ApiError::NotSupported.rpc_code(), codes::NOT_SUPPORTED);
        assert_eq!(
            ApiError::Vendor { code: "1".into() }.rpc_code(),
            codes::VENDOR
        );
        assert_eq!(ApiError::Protocol("x".into()).rpc_code(), codes::VENDOR);
    }
    fn alarm(id: &str, at: &str) -> CloudAlarm {
        CloudAlarm {
            id: id.into(),
            serial: "FAKE0001".into(),
            raw_kind: String::new(),
            title: None,
            at: at.into(),
            pic_url: None,
        }
    }

    #[test]
    fn page_cursor_is_always_a_number() {
        assert_eq!(
            alarm("123456", "2025-01-01T10:00:00Z")
                .page_cursor()
                .as_deref(),
            Some("123456")
        );
        assert_eq!(
            alarm("m5", "2025-01-01T10:00:00Z").page_cursor().as_deref(),
            Some("1735725600000")
        );
        assert_eq!(alarm("m5", "not a time").page_cursor(), None);
    }
}
