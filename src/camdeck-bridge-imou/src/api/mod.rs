//! The Imou Open Platform cloud API abstraction.
//!
//! [`CloudApi`] is the seam: real HTTP/TLS client (`client.rs`) talks to `openapi.easy4ip.com`,
//! while `fake.rs` provides deterministic in-memory fixtures for fake mode and tests.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::Mutex as StdMutex;
use std::sync::atomic::AtomicU32;

use camdeck_bridge::proto::codes;
use camdeck_bridge::proto::methods::{SecretValue, SettingKey, SettingValue, StorageCard};
use md5::{Digest, Md5};
use secrecy::{ExposeSecret, SecretString};

pub mod client;
mod dns;
mod domain;
pub mod fake;
pub mod models;
pub mod sign;
pub mod vendor;

pub use client::{HttpApi, install_crypto_provider};

pub use camdeck_bridge_sdk::BoxFut;

/// Default API host for Imou Open Platform.
pub const DEFAULT_API_HOST: &str = "https://openapi.easy4ip.com";
/// Maximum token refresh requests allowed per calendar day (vendor limit: 2000/day).
pub const DAILY_TOKEN_LIMIT: u32 = 2000;

/// Credential key: App ID.
const KEY_APP_ID: &str = "appId";
/// Credential key: App Secret.
const KEY_APP_SECRET: &str = "appSecret";
/// Credential key: Access Token.
const KEY_ACCESS_TOKEN: &str = "accessToken";
/// Credential key: API Host/Domain.
const KEY_API_DOMAIN: &str = "apiDomain";
/// Credential key: Token expiration unix timestamp.
const KEY_TOKEN_EXPIRES_AT: &str = "tokenExpiresAt";

/// An active or saved Imou cloud session.
#[derive(Clone)]
pub struct Session {
    pub account_id: String,
    pub app_id: String,
    pub app_secret: SecretString,
    pub access_token: SecretString,
    pub token_expires_at: i64,
    pub api_domain: String,
    pub daily_token_requests: Arc<AtomicU32>,
    pub daily_token_reset_date: Arc<StdMutex<String>>,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("account_id", &self.account_id)
            .field("app_id", &mask_app_id(&self.app_id))
            .field("api_domain", &self.api_domain)
            .field("token_expires_at", &self.token_expires_at)
            .finish_non_exhaustive()
    }
}

impl Session {
    /// Serializes session credentials for storage by the core.
    #[must_use]
    pub fn to_credentials(&self) -> BTreeMap<String, SecretValue> {
        let sec = |s: &str| SecretValue {
            secret: s.to_string(),
        };
        BTreeMap::from([
            (KEY_APP_ID.to_string(), sec(&self.app_id)),
            (
                KEY_APP_SECRET.to_string(),
                sec(self.app_secret.expose_secret()),
            ),
            (
                KEY_ACCESS_TOKEN.to_string(),
                sec(self.access_token.expose_secret()),
            ),
            (KEY_API_DOMAIN.to_string(), sec(&self.api_domain)),
            (
                KEY_TOKEN_EXPIRES_AT.to_string(),
                sec(&self.token_expires_at.to_string()),
            ),
        ])
    }

    /// Reconstructs a session from stored credentials.
    /// Missing `appId` or `appSecret` returns [`ApiError::Auth`]; an `apiDomain` that is not
    /// an Imou host returns [`ApiError::ForeignApiDomain`] (the user signs in again).
    pub fn from_credentials(c: &BTreeMap<String, SecretValue>) -> Result<Self, ApiError> {
        let get = |k: &str| {
            c.get(k)
                .map(|v| v.secret.clone())
                .filter(|s| !s.is_empty())
                .ok_or(ApiError::Auth)
        };
        let app_id = get(KEY_APP_ID)?;
        let app_secret = SecretString::from(get(KEY_APP_SECRET)?);
        let access_token = SecretString::from(
            c.get(KEY_ACCESS_TOKEN)
                .map_or_else(String::new, |v| v.secret.clone()),
        );
        let api_domain = domain::stored_api_base(c.get(KEY_API_DOMAIN).map_or("", |v| &v.secret))?;
        let token_expires_at = c
            .get(KEY_TOKEN_EXPIRES_AT)
            .and_then(|v| v.secret.parse::<i64>().ok())
            .unwrap_or(0);
        let account_id = account_id_for(&app_id);

        Ok(Self {
            account_id,
            app_id,
            app_secret,
            access_token,
            token_expires_at,
            api_domain,
            daily_token_requests: Arc::new(AtomicU32::new(0)),
            daily_token_reset_date: Arc::new(StdMutex::new(String::new())),
        })
    }
}

/// A camera as reported by the cloud.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloudDevice {
    pub serial: String,
    pub name: String,
    pub model: Option<String>,
    pub firmware: Option<String>,
    pub online: bool,
    pub abilities: String,
    pub channels: Vec<CloudChannel>,
    pub local_ip: Option<String>,
}

/// A channel belonging to a camera.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloudChannel {
    pub channel_id: String,
    pub name: String,
    pub online: bool,
    pub abilities: String,
}

/// One Collection Point (preset).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloudPreset {
    pub index: u32,
    pub name: String,
}

/// One alarm event from the cloud.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloudAlarm {
    pub id: String,
    pub serial: String,
    pub raw_kind: String,
    pub at: String,
    pub pic_url: Option<String>,
}

/// One cloud recording, in Unix seconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CloudRecord {
    pub start_unix: i64,
    pub stop_unix: i64,
}

/// An alarm picture still.
#[derive(Clone, PartialEq, Eq)]
pub struct AlarmPicture {
    pub mime: &'static str,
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

/// Everything that can go wrong talking to the Imou cloud.
#[derive(Clone, Debug, thiserror::Error)]
pub enum ApiError {
    #[error("appId or appSecret rejected")]
    Auth,
    #[error("accessToken expired")]
    TokenExpired,
    #[error("token request daily limit ({}/day) reached", DAILY_TOKEN_LIMIT)]
    TokenRateLimit,
    #[error("monthly API quota (30k requests) exceeded")]
    MonthlyQuotaExceeded,
    #[error("developer account device limit reached (max 5 devices, FL1001)")]
    DeviceLimitExceeded,
    #[error("camera offline")]
    DeviceOffline,
    #[error("cloud unreachable: {0}")]
    Offline(String),
    #[error("cloud timed out")]
    Timeout,
    #[error("rate limited by cloud")]
    RateLimited,
    #[error("not supported by this camera")]
    NotSupported,
    /// No connected account lists the camera.
    #[error("unknown device")]
    UnknownDevice,
    #[error("cloud error {code}: {msg}")]
    Vendor { code: String, msg: String },
    #[error("unexpected cloud response: {0}")]
    Protocol(String),
    /// The API domain (from the cloud or from stored credentials) is not an Imou host.
    /// The text is fixed: it never carries the domain or a token.
    #[error("cloud API domain is not an Imou host")]
    ForeignApiDomain,
}

impl ApiError {
    /// A refused refresh that only a new sign-in can fix: the cloud rejected the token,
    /// or its reply pointed at a host that is not an Imou server.
    #[must_use]
    pub fn needs_sign_in(&self) -> bool {
        matches!(
            self,
            Self::Auth | Self::TokenExpired | Self::TokenRateLimit | Self::ForeignApiDomain
        )
    }

    /// Maps to camdeck-bridge/1 RPC error codes.
    #[must_use]
    pub fn rpc_code(&self) -> i32 {
        match self {
            Self::Auth | Self::TokenExpired => codes::AUTH,
            Self::TokenRateLimit | Self::MonthlyQuotaExceeded | Self::RateLimited => {
                codes::RATE_LIMITED
            }
            Self::Offline(_) | Self::DeviceOffline => codes::OFFLINE,
            Self::Timeout => codes::TIMEOUT,
            Self::NotSupported => codes::NOT_SUPPORTED,
            Self::UnknownDevice => codes::INVALID_PARAMS,
            Self::DeviceLimitExceeded
            | Self::Vendor { .. }
            | Self::Protocol(_)
            | Self::ForeignApiDomain => codes::VENDOR,
        }
    }
}

/// The operations the bridge makes against the Imou cloud.
pub trait CloudApi: Send + Sync + 'static {
    /// Exchanges appId and appSecret for an initial accessToken.
    fn login<'a>(
        &'a self,
        app_id: &'a str,
        app_secret: &'a SecretString,
    ) -> BoxFut<'a, Result<Session, ApiError>>;

    /// Refreshes the accessToken for an active session.
    fn refresh_token<'a>(&'a self, s: &'a Session) -> BoxFut<'a, Result<Session, ApiError>>;

    /// Lists cameras on the account.
    fn devices<'a>(&'a self, s: &'a Session) -> BoxFut<'a, Result<Vec<CloudDevice>, ApiError>>;

    /// Moves a PTZ camera (operation 0..10, duration in ms).
    fn ptz_move<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        operation: u8,
        duration_ms: u32,
    ) -> BoxFut<'a, Result<(), ApiError>>;

    /// Lists collection points (presets).
    fn collections<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
    ) -> BoxFut<'a, Result<Vec<CloudPreset>, ApiError>>;

    /// Turns the camera to a collection point.
    fn turn_collection<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        collection_id: u32,
    ) -> BoxFut<'a, Result<(), ApiError>>;

    /// Saves the camera's current position as a collection point and returns its id.
    fn set_collection<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        name: &'a str,
    ) -> BoxFut<'a, Result<u32, ApiError>>;

    /// Renames a collection point.
    fn rename_collection<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        id: u32,
        name: &'a str,
    ) -> BoxFut<'a, Result<(), ApiError>>;

    /// Deletes a collection point.
    fn delete_collection<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        id: u32,
    ) -> BoxFut<'a, Result<(), ApiError>>;

    /// Reads a setting value.
    fn get_setting<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        key: SettingKey,
    ) -> BoxFut<'a, Result<SettingValue, ApiError>>;

    /// Updates a setting value.
    fn set_setting<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        key: SettingKey,
        value: &'a SettingValue,
    ) -> BoxFut<'a, Result<SettingValue, ApiError>>;

    /// Queries alarm events for an account or device.
    fn alarms<'a>(
        &'a self,
        s: &'a Session,
        serial: Option<&'a str>,
        cursor_time: Option<i64>,
    ) -> BoxFut<'a, Result<Vec<CloudAlarm>, ApiError>>;

    /// Fetches an alarm picture, capped at 2 MB. The URL must be `https` on a public host, at
    /// most three redirects are followed (each re-checked) and no credentials are sent.
    fn alarm_picture<'a>(
        &'a self,
        s: &'a Session,
        url: &'a str,
    ) -> BoxFut<'a, Result<AlarmPicture, ApiError>>;

    /// Restarts the camera (`restartDevice`).
    fn reboot<'a>(&'a self, _s: &'a Session, _serial: &'a str) -> BoxFut<'a, Result<(), ApiError>> {
        Box::pin(async { Err(ApiError::NotSupported) })
    }

    /// Reads the SD card state and size (`deviceSdcardStatus` + `deviceStorage`).
    fn storage<'a>(
        &'a self,
        _s: &'a Session,
        _serial: &'a str,
    ) -> BoxFut<'a, Result<Vec<StorageCard>, ApiError>> {
        Box::pin(async { Err(ApiError::NotSupported) })
    }

    /// Lists the cloud recordings between two Unix times (`queryCloudRecords`).
    fn cloud_records<'a>(
        &'a self,
        _s: &'a Session,
        _serial: &'a str,
        _begin: i64,
        _end: i64,
    ) -> BoxFut<'a, Result<Vec<CloudRecord>, ApiError>> {
        Box::pin(async { Err(ApiError::NotSupported) })
    }
}

/// Stable account ID for an App ID: `imo-` plus first 12 hex characters of MD5.
#[must_use]
pub fn account_id_for(app_id: &str) -> String {
    let digest = Md5::digest(app_id.trim().to_lowercase().as_bytes());
    let hex = format!("{digest:x}");
    let prefix = hex.get(..12).unwrap_or(&hex);
    format!("imo-{prefix}")
}

/// Masks an App ID for safe display: leaves first 2 and last 2 characters visible.
#[must_use]
pub fn mask_app_id(app_id: &str) -> String {
    let trimmed = app_id.trim();
    if trimmed.len() <= 4 {
        return "****".to_string();
    }
    let start = &trimmed[..2];
    let end = &trimmed[trimmed.len() - 2..];
    format!("{start}****{end}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_id_is_stable_and_short() {
        let id1 = account_id_for("app_1234567890abcdef");
        let id2 = account_id_for("app_1234567890abcdef");
        assert_eq!(id1, id2);
        assert!(id1.starts_with("imo-"));
        assert_eq!(id1.len(), 16);
    }

    #[test]
    fn mask_app_id_masks_middle() {
        assert_eq!(mask_app_id("abcdef1234"), "ab****34");
        assert_eq!(mask_app_id("ab"), "****");
    }

    #[test]
    fn session_credentials_roundtrip() {
        let session = Session {
            account_id: "imo-test".into(),
            app_id: "test-app-id".into(),
            app_secret: SecretString::from("test-app-secret"),
            access_token: SecretString::from("test-access-token"),
            token_expires_at: 1735000000,
            api_domain: "https://openapi.easy4ip.com".into(),
            daily_token_requests: Arc::new(AtomicU32::new(5)),
            daily_token_reset_date: Arc::new(StdMutex::new("2026-11-25".into())),
        };
        let creds = session.to_credentials();
        let restored = Session::from_credentials(&creds).unwrap();
        assert_eq!(restored.app_id, "test-app-id");
        assert_eq!(
            restored.app_secret.expose_secret(),
            session.app_secret.expose_secret()
        );
        assert_eq!(
            restored.access_token.expose_secret(),
            session.access_token.expose_secret()
        );
        assert_eq!(restored.token_expires_at, 1735000000);
        assert_eq!(restored.api_domain, "https://openapi.easy4ip.com");
    }
}
