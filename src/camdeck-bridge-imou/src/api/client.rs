//! HTTP client implementation of [`CloudApi`] for Imou Open Platform.
//!
//! Handles request signing, token lifecycle and caching, error mapping, and rate limits.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use camdeck_bridge::proto::methods::{SettingKey, SettingValue, StorageCard};
use camdeck_bridge_sdk::http::{
    CONNECT_TIMEOUT, MAX_PICTURE_HOPS, REQUEST_TIMEOUT, fixed_base_url, public_host,
};
use camdeck_bridge_sdk::lock;
use secrecy::ExposeSecret;
use serde::de::DeserializeOwned;
use serde_json::json;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use uuid::Uuid;

use super::dns::PublicOnlyDns;
use super::models::{
    AlarmListData, ApiResponse, ApiResult, CollectionData, DeviceListData, ImouDeviceItem,
    SystemHeader, TokenData,
};
use super::sign::sign_request;
use super::vendor::{self, SIREN_AUTO_STOP};
use super::{
    AlarmPicture, ApiError, BoxFut, CloudAlarm, CloudApi, CloudChannel, CloudDevice, CloudPreset,
    CloudRecord, DAILY_TOKEN_LIMIT, DEFAULT_API_HOST, Session, account_id_for,
};

mod cloud;
mod maintenance;

/// A JSON API reply larger than this is refused (device pages are a few KB).
const MAX_API_REPLY_BYTES: usize = 4 * 1024 * 1024;
const MAX_PICTURE_BYTES: usize = 2 * 1024 * 1024; // the `events.picture` cap in docs/bridge-protocol.md

/// Sent on every request; the open platform needs no particular client name.
const USER_AGENT: &str = concat!("camdeck-bridge-imou/", env!("CARGO_PKG_VERSION"));

/// Fixed text: a reqwest error's text carries the URL, which for a picture is a signed one.
fn picture_url_unusable() -> ApiError {
    ApiError::Protocol("alarm picture URL is not usable".into())
}

/// A failed picture fetch, with fixed text for the same reason as [`picture_url_unusable`].
fn picture_transport_error(e: reqwest::Error) -> ApiError {
    if super::dns::is_refusal(&e) {
        // The resolver refused a non-public answer: same error as a refused URL.
        picture_url_unusable()
    } else if e.is_timeout() {
        ApiError::Timeout
    } else {
        ApiError::Offline("alarm picture fetch failed".into())
    }
}

/// Installs rustls's `ring` crypto provider. Idempotent.
pub fn install_crypto_provider() {
    let _ = rustls::crypto::ring::default_provider().install_default();
}

enum BaseHost {
    Cloud,
    Fixed(String),
}

/// The HTTP API client.
pub struct HttpApi {
    client: reqwest::Client,
    /// Fetches alarm pictures. Against the real cloud it resolves names with
    /// [`PublicOnlyDns`], so a picture host cannot resolve to this machine or the LAN; API
    /// calls (`client`) keep the system resolver. With a fixed base URL it is `client`.
    picture_client: reqwest::Client,
    base: BaseHost,
}

impl HttpApi {
    /// Talks to the real Imou Open Platform servers.
    pub fn new() -> Result<Self, ApiError> {
        Self::build(BaseHost::Cloud, REQUEST_TIMEOUT)
    }

    /// Sends every request to `base` (for tests / wiremock).
    pub fn with_base_url(base: &str) -> Result<Self, ApiError> {
        Self::with_base_url_and_timeout(base, REQUEST_TIMEOUT)
    }

    /// Like [`HttpApi::with_base_url`] with custom timeout.
    pub fn with_base_url_and_timeout(base: &str, timeout: Duration) -> Result<Self, ApiError> {
        let base = fixed_base_url(base).ok_or_else(|| {
            ApiError::Protocol("base URL must start with http:// or https://".into())
        })?;
        Self::build(BaseHost::Fixed(base), timeout)
    }

    /// The client never follows a redirect: API calls get none, and an alarm picture follows
    /// its own, each one re-checked (see [`HttpApi::fetch_picture`]).
    fn build(base: BaseHost, timeout: Duration) -> Result<Self, ApiError> {
        Self::build_with_dns(base, timeout, PublicOnlyDns::system())
    }

    /// [`HttpApi::build`] with the resolver the cloud picture client uses (tests pass a fake).
    fn build_with_dns(
        base: BaseHost,
        timeout: Duration,
        picture_dns: PublicOnlyDns,
    ) -> Result<Self, ApiError> {
        install_crypto_provider();
        let builder = || {
            reqwest::Client::builder()
                .tls_backend_rustls()
                .user_agent(USER_AGENT)
                .timeout(timeout)
                .connect_timeout(CONNECT_TIMEOUT)
                .redirect(reqwest::redirect::Policy::none())
        };
        let unbuilt = |_| ApiError::Protocol("HTTP client could not be built".into());
        let client = builder().build().map_err(unbuilt)?;
        let picture_client = match base {
            // `no_proxy` is load-bearing: with a system proxy the proxy resolves the target
            // itself, so `PublicOnlyDns` would never see the name.
            BaseHost::Cloud => builder()
                .no_proxy()
                .dns_resolver(picture_dns)
                .build()
                .map_err(unbuilt)?,
            BaseHost::Fixed(_) => client.clone(),
        };
        Ok(Self {
            client,
            picture_client,
            base,
        })
    }

    /// A picture URL must be `https` on a public host. Only a fixed base URL (tests, wiremock)
    /// may also use `http` and a local host. The error never names the URL or its host.
    fn check_picture_url(&self, url: &str) -> Result<reqwest::Url, ApiError> {
        let url = reqwest::Url::parse(url.trim()).map_err(|_| picture_url_unusable())?;
        let ok = match self.base {
            BaseHost::Fixed(_) => matches!(url.scheme(), "http" | "https") && url.has_host(),
            BaseHost::Cloud => url.scheme() == "https" && url.host_str().is_some_and(public_host),
        };
        if ok {
            Ok(url)
        } else {
            Err(picture_url_unusable())
        }
    }

    /// The URL a redirect from `from` points to, held to the same rules as the first one.
    fn redirect_target(
        &self,
        from: &reqwest::Url,
        location: &str,
    ) -> Result<reqwest::Url, ApiError> {
        let next = from.join(location).map_err(|_| picture_url_unusable())?;
        self.check_picture_url(next.as_str())
    }

    /// Fetches a picture with no credentials, following at most [`MAX_PICTURE_HOPS`]
    /// redirects. The body is read in chunks and the read stops as soon as it passes
    /// [`MAX_PICTURE_BYTES`], so an oversized or endless reply is never buffered.
    async fn fetch_picture(&self, mut url: reqwest::Url) -> Result<Vec<u8>, ApiError> {
        let too_large = || ApiError::Protocol("alarm picture exceeds 2 MB".into());
        for _ in 0..=MAX_PICTURE_HOPS {
            let mut resp = self
                .picture_client
                .get(url.clone())
                .send()
                .await
                .map_err(picture_transport_error)?;
            let status = resp.status();
            if status.is_redirection() {
                let location = resp
                    .headers()
                    .get(reqwest::header::LOCATION)
                    .and_then(|v| v.to_str().ok())
                    .ok_or_else(picture_url_unusable)?;
                url = self.redirect_target(&url, location)?;
                continue;
            }
            if !status.is_success() {
                return Err(ApiError::Offline(format!("HTTP status {status}")));
            }
            if resp
                .content_length()
                .is_some_and(|len| len > MAX_PICTURE_BYTES as u64)
            {
                return Err(too_large());
            }
            let mut body = Vec::new();
            while let Some(chunk) = resp.chunk().await.map_err(picture_transport_error)? {
                if body.len() + chunk.len() > MAX_PICTURE_BYTES {
                    return Err(too_large());
                }
                body.extend_from_slice(&chunk);
            }
            return Ok(body);
        }
        Err(ApiError::Protocol(
            "alarm picture redirected too many times".into(),
        ))
    }

    fn resolve_url(&self, session_domain: &str, endpoint: &str) -> String {
        let endpoint = endpoint.trim_start_matches('/');
        match &self.base {
            BaseHost::Fixed(base) => format!("{base}/{endpoint}"),
            BaseHost::Cloud => {
                let domain = if session_domain.is_empty() {
                    DEFAULT_API_HOST
                } else {
                    session_domain.trim_end_matches('/')
                };
                format!("{domain}/{endpoint}")
            }
        }
    }

    /// Checks and updates daily token request counter.
    fn check_and_increment_daily_token(session: &Session) -> Result<(), ApiError> {
        let now = OffsetDateTime::now_utc();
        let today = format!(
            "{:04}-{:02}-{:02}",
            now.year(),
            now.month() as u8,
            now.day()
        );

        let mut date_lock = lock(&session.daily_token_reset_date);
        if *date_lock != today {
            *date_lock = today;
            session.daily_token_requests.store(0, Ordering::SeqCst);
        }

        let count = session.daily_token_requests.fetch_add(1, Ordering::SeqCst);
        if count >= DAILY_TOKEN_LIMIT {
            return Err(ApiError::TokenRateLimit);
        }
        Ok(())
    }

    async fn post_endpoint<T: serde::Serialize, R: DeserializeOwned + Default>(
        &self,
        url: &str,
        app_id: &str,
        app_secret: &str,
        params: T,
    ) -> Result<R, ApiError> {
        let now = OffsetDateTime::now_utc().unix_timestamp();
        let nonce = Uuid::new_v4().to_string();
        let sign = sign_request(now, &nonce, app_secret);

        let system = SystemHeader {
            ver: "1.0".into(),
            app_id: app_id.to_string(),
            time: now,
            nonce,
            sign,
        };

        let body = json!({
            "system": system,
            "params": params,
            "id": Uuid::new_v4().to_string(),
        });

        let resp = self
            .client
            .post(url)
            .json(&body)
            .send()
            .await
            .map_err(|e| {
                if e.is_timeout() {
                    ApiError::Timeout
                } else {
                    ApiError::Offline(e.to_string())
                }
            })?;

        let status = resp.status();
        if !status.is_success() {
            return Err(ApiError::Offline(format!("HTTP status {status}")));
        }

        let bytes = read_capped(resp, MAX_API_REPLY_BYTES).await?;
        let envelope: ApiResponse<R> = serde_json::from_slice(&bytes)
            .map_err(|e| ApiError::Protocol(format!("invalid JSON envelope: {e}")))?;

        map_api_result(envelope.result)
    }
}

/// Reads a reply body in chunks and stops as soon as it passes `max` bytes, so an oversized
/// or endless reply is never buffered whole.
async fn read_capped(mut resp: reqwest::Response, max: usize) -> Result<Vec<u8>, ApiError> {
    let too_large = || ApiError::Protocol("reply too large".into());
    if resp.content_length().is_some_and(|len| len > max as u64) {
        return Err(too_large());
    }
    let mut body = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(|e| {
        if e.is_timeout() {
            ApiError::Timeout
        } else {
            ApiError::Offline(e.to_string())
        }
    })? {
        if body.len() + chunk.len() > max {
            return Err(too_large());
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

fn map_api_result<T: Default>(result: ApiResult<T>) -> Result<T, ApiError> {
    match result.code.as_str() {
        "0" => Ok(result.data.unwrap_or_default()),
        "TK1002" | "TK1003" => Err(ApiError::TokenExpired),
        "OP1001" | "OP1002" | "OP1005" => Err(ApiError::Auth),
        "OP1013" => Err(ApiError::MonthlyQuotaExceeded),
        "OP1014" => Err(ApiError::RateLimited),
        "FL1001" => Err(ApiError::DeviceLimitExceeded),
        "DV1007" | "DV1014" | "DV1030" => Err(ApiError::DeviceOffline),
        "DV1019" | "DV1026" => Err(ApiError::NotSupported),
        _ => Err(ApiError::Vendor {
            code: result.code,
            msg: result.msg,
        }),
    }
}

fn convert_device(d: ImouDeviceItem) -> CloudDevice {
    let online = d.status.eq_ignore_ascii_case("online") || d.status == "1";
    let abilities = d.device_ability.unwrap_or_default();
    let channels = d
        .channels
        .into_iter()
        .map(|c| CloudChannel {
            channel_id: c.channel_id,
            name: c.channel_name,
            online: c.status.eq_ignore_ascii_case("online") || c.status == "1",
            abilities: c.channel_ability.unwrap_or_default(),
        })
        .collect();

    CloudDevice {
        serial: d.device_id,
        name: d.device_name,
        model: d.device_model,
        firmware: d.device_version,
        online,
        abilities,
        channels,
        local_ip: None,
    }
}

impl CloudApi for HttpApi {
    fn login<'a>(
        &'a self,
        app_id: &'a str,
        app_secret: &'a secrecy::SecretString,
    ) -> BoxFut<'a, Result<Session, ApiError>> {
        Box::pin(async move {
            let session = Session {
                account_id: account_id_for(app_id),
                app_id: app_id.to_string(),
                app_secret: app_secret.clone(),
                access_token: secrecy::SecretString::from(String::new()),
                token_expires_at: 0,
                api_domain: DEFAULT_API_HOST.to_string(),
                daily_token_requests: Arc::new(std::sync::atomic::AtomicU32::new(0)),
                daily_token_reset_date: Arc::new(std::sync::Mutex::new(String::new())),
            };
            Self::check_and_increment_daily_token(&session)?;

            let url = self.resolve_url(DEFAULT_API_HOST, "openapi/accessToken");
            let token_data: TokenData = self
                .post_endpoint(
                    &url,
                    app_id,
                    app_secret.expose_secret(),
                    serde_json::Map::new(),
                )
                .await?;

            if token_data.access_token.is_empty() {
                return Err(ApiError::Protocol(
                    "missing accessToken in login response".into(),
                ));
            }

            let now = OffsetDateTime::now_utc().unix_timestamp();
            let expires_in = token_data.expire_time.unwrap_or(604800);
            let api_domain = token_data
                .current_domain
                .unwrap_or_else(|| DEFAULT_API_HOST.to_string());

            Ok(Session {
                account_id: session.account_id,
                app_id: session.app_id,
                app_secret: session.app_secret,
                access_token: secrecy::SecretString::from(token_data.access_token),
                token_expires_at: now + expires_in,
                api_domain,
                daily_token_requests: session.daily_token_requests,
                daily_token_reset_date: session.daily_token_reset_date,
            })
        })
    }

    fn refresh_token<'a>(&'a self, s: &'a Session) -> BoxFut<'a, Result<Session, ApiError>> {
        Box::pin(async move {
            Self::check_and_increment_daily_token(s)?;
            let url = self.resolve_url(&s.api_domain, "openapi/accessToken");
            let token_data: TokenData = self
                .post_endpoint(
                    &url,
                    &s.app_id,
                    s.app_secret.expose_secret(),
                    serde_json::Map::new(),
                )
                .await?;

            let now = OffsetDateTime::now_utc().unix_timestamp();
            let expires_in = token_data.expire_time.unwrap_or(604800);
            let api_domain = token_data
                .current_domain
                .unwrap_or_else(|| s.api_domain.clone());

            Ok(Session {
                account_id: s.account_id.clone(),
                app_id: s.app_id.clone(),
                app_secret: s.app_secret.clone(),
                access_token: secrecy::SecretString::from(token_data.access_token),
                token_expires_at: now + expires_in,
                api_domain,
                daily_token_requests: s.daily_token_requests.clone(),
                daily_token_reset_date: s.daily_token_reset_date.clone(),
            })
        })
    }

    fn devices<'a>(&'a self, s: &'a Session) -> BoxFut<'a, Result<Vec<CloudDevice>, ApiError>> {
        Box::pin(async move {
            let url = self.resolve_url(&s.api_domain, "openapi/listDeviceDetailsByPage");
            let params = json!({
                "token": s.access_token.expose_secret(),
                "page": 1,
                "pageSize": 30
            });
            let data: DeviceListData = self
                .post_endpoint(&url, &s.app_id, s.app_secret.expose_secret(), params)
                .await?;

            Ok(data.device_list.into_iter().map(convert_device).collect())
        })
    }

    fn ptz_move<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        operation: u8,
        duration_ms: u32,
    ) -> BoxFut<'a, Result<(), ApiError>> {
        Box::pin(async move {
            let url = self.resolve_url(&s.api_domain, "openapi/controlMovePTZ");
            let params = json!({
                "token": s.access_token.expose_secret(),
                "deviceId": serial,
                "channelId": "0",
                "operation": operation,
                "duration": duration_ms
            });
            let _: serde_json::Value = self
                .post_endpoint(&url, &s.app_id, s.app_secret.expose_secret(), params)
                .await?;
            Ok(())
        })
    }

    fn collections<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
    ) -> BoxFut<'a, Result<Vec<CloudPreset>, ApiError>> {
        Box::pin(async move {
            let url = self.resolve_url(&s.api_domain, "openapi/getCollection");
            let params = json!({
                "token": s.access_token.expose_secret(),
                "deviceId": serial,
                "channelId": "0"
            });
            let data: CollectionData = self
                .post_endpoint(&url, &s.app_id, s.app_secret.expose_secret(), params)
                .await?;

            Ok(data
                .collections
                .into_iter()
                .map(|c| CloudPreset {
                    index: c.id,
                    name: c.name,
                })
                .collect())
        })
    }

    fn turn_collection<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        collection_id: u32,
    ) -> BoxFut<'a, Result<(), ApiError>> {
        Box::pin(async move {
            let url = self.resolve_url(&s.api_domain, "openapi/turnCollection");
            let params = json!({
                "token": s.access_token.expose_secret(),
                "deviceId": serial,
                "channelId": "0",
                "collectionId": collection_id
            });
            let _: serde_json::Value = self
                .post_endpoint(&url, &s.app_id, s.app_secret.expose_secret(), params)
                .await?;
            Ok(())
        })
    }

    fn set_collection<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        name: &'a str,
    ) -> BoxFut<'a, Result<u32, ApiError>> {
        Box::pin(async move {
            // The cloud addresses collection points by name only, so the new point is found by
            // diffing the list around the call, and a name that is already taken is refused
            // (a second point with the same name could never be renamed or deleted safely).
            let before = self.collections(s, serial).await?;
            if before.iter().any(|p| p.name == name) {
                return Err(ambiguous_collection());
            }
            let url = self.resolve_url(&s.api_domain, "openapi/setCollection");
            let params = json!({
                "token": s.access_token.expose_secret(),
                "deviceId": serial,
                "channelId": "0",
                "name": name
            });
            let _: serde_json::Value = self
                .post_endpoint(&url, &s.app_id, s.app_secret.expose_secret(), params)
                .await?;
            let after = self.collections(s, serial).await?;
            let mut added = after
                .iter()
                .filter(|p| !before.iter().any(|b| b.index == p.index));
            match (added.next(), added.next()) {
                // Exactly one new point is ours even if the cloud normalised its name.
                (Some(p), None) => Ok(p.index),
                (None, _) => Err(ApiError::Protocol(
                    "collection saved but getCollection shows no new point".into(),
                )),
                _ => Err(ambiguous_collection()),
            }
        })
    }

    fn rename_collection<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        id: u32,
        name: &'a str,
    ) -> BoxFut<'a, Result<(), ApiError>> {
        Box::pin(async move {
            let presets = self.collections(s, serial).await?;
            let old_name = unique_collection_name(&presets, id)?;
            if presets.iter().any(|p| p.index != id && p.name == name) {
                return Err(ambiguous_collection());
            }
            let url = self.resolve_url(&s.api_domain, "openapi/modifyCollection");
            let params = json!({
                "token": s.access_token.expose_secret(),
                "deviceId": serial,
                "channelId": "0",
                "oldName": old_name,
                "newName": name
            });
            let _: serde_json::Value = self
                .post_endpoint(&url, &s.app_id, s.app_secret.expose_secret(), params)
                .await?;
            Ok(())
        })
    }

    fn delete_collection<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        id: u32,
    ) -> BoxFut<'a, Result<(), ApiError>> {
        Box::pin(async move {
            let presets = self.collections(s, serial).await?;
            let name = unique_collection_name(&presets, id)?;
            let url = self.resolve_url(&s.api_domain, "openapi/deleteCollection");
            let params = json!({
                "token": s.access_token.expose_secret(),
                "deviceId": serial,
                "channelId": "0",
                "names": [name]
            });
            let _: serde_json::Value = self
                .post_endpoint(&url, &s.app_id, s.app_secret.expose_secret(), params)
                .await?;
            Ok(())
        })
    }
    fn get_setting<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        key: SettingKey,
    ) -> BoxFut<'a, Result<SettingValue, ApiError>> {
        Box::pin(async move {
            let status_switch = |enable_type: &'static str| async move {
                let url = self.resolve_url(&s.api_domain, "openapi/getDeviceCameraStatus");
                let params = json!({
                    "token": s.access_token.expose_secret(),
                    "deviceId": serial,
                    "channelId": "0",
                    "enableType": enable_type,
                });
                let data: serde_json::Value = self
                    .post_endpoint(&url, &s.app_id, s.app_secret.expose_secret(), params)
                    .await?;
                let enabled = data
                    .pointer("/enable")
                    .and_then(serde_json::Value::as_bool)
                    .or_else(|| {
                        data.pointer("/status")
                            .and_then(serde_json::Value::as_str)
                            .map(|st| {
                                st.eq_ignore_ascii_case(enable_type) || st == "on" || st == "1"
                            })
                    })
                    .unwrap_or(false);
                Ok(SettingValue::Switch(enabled))
            };
            match key {
                SettingKey::Privacy => status_switch("closeCamera").await,
                SettingKey::HumanDetection => status_switch("headerDetect").await,
                SettingKey::VehicleDetection => status_switch("aiCar").await,
                SettingKey::Tracking => status_switch("smartTrack").await,
                SettingKey::AlarmLight => status_switch("whiteLight").await,
                SettingKey::StatusLed => status_switch("breathingLight").await,
                SettingKey::Siren => Ok(SettingValue::Switch(false)),
                SettingKey::ImageFlip => {
                    let url = self.resolve_url(&s.api_domain, "openapi/frameReverseStatus");
                    let params = json!({
                        "token": s.access_token.expose_secret(),
                        "deviceId": serial,
                        "channelId": "0"
                    });
                    let data: serde_json::Value = self
                        .post_endpoint(&url, &s.app_id, s.app_secret.expose_secret(), params)
                        .await?;
                    let raw = data
                        .pointer("/direction")
                        .and_then(serde_json::Value::as_str)
                        .ok_or_else(|| {
                            ApiError::Protocol("missing direction in frameReverseStatus".into())
                        })?;
                    let reversed = match raw {
                        "reverse" => true,
                        "normal" => false,
                        _ => {
                            return Err(ApiError::Protocol(
                                "unknown direction in frameReverseStatus".into(),
                            ));
                        }
                    };
                    Ok(SettingValue::Switch(reversed))
                }
                SettingKey::NightVision => {
                    let url = self.resolve_url(&s.api_domain, "openapi/getNightVisionMode");
                    let params = json!({
                        "token": s.access_token.expose_secret(),
                        "deviceId": serial,
                        "channelId": "0"
                    });
                    let data: serde_json::Value = self
                        .post_endpoint(&url, &s.app_id, s.app_secret.expose_secret(), params)
                        .await?;
                    let raw = data
                        .pointer("/mode")
                        .and_then(serde_json::Value::as_str)
                        .ok_or_else(|| {
                            ApiError::Protocol("missing mode in getNightVisionMode".into())
                        })?;
                    let mode = vendor::canonical_night_vision(raw).ok_or_else(|| {
                        ApiError::Protocol(format!("unknown Imou night vision mode {raw:?}"))
                    })?;
                    Ok(SettingValue::Mode(mode.to_string()))
                }
                SettingKey::DetectionArea => {
                    let url = self.resolve_url(&s.api_domain, "openapi/getDeviceAlarmParam");
                    let params = json!({
                        "token": s.access_token.expose_secret(),
                        "deviceId": serial,
                        "channelId": "0"
                    });
                    let data: serde_json::Value = self
                        .post_endpoint(&url, &s.app_id, s.app_secret.expose_secret(), params)
                        .await?;
                    vendor::parse_alarm_region(&data)
                        .map(SettingValue::Area)
                        .ok_or_else(|| ApiError::Protocol("unreadable alarm region".into()))
                }
                _ => Err(ApiError::NotSupported),
            }
        })
    }

    fn set_setting<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        key: SettingKey,
        value: &'a SettingValue,
    ) -> BoxFut<'a, Result<SettingValue, ApiError>> {
        Box::pin(async move {
            match (key, value) {
                (SettingKey::DetectionArea, SettingValue::Area(area)) => {
                    let region = vendor::region_string(area)
                        .ok_or_else(|| ApiError::Protocol("alarm region is too wide".into()))?;
                    let url = self.resolve_url(&s.api_domain, "openapi/setDeviceAlarmRegion");
                    let params = json!({
                        "token": s.access_token.expose_secret(),
                        "deviceId": serial,
                        "channelId": "0",
                        "region": region
                    });
                    let _: serde_json::Value = self
                        .post_endpoint(&url, &s.app_id, s.app_secret.expose_secret(), params)
                        .await?;
                    Ok(SettingValue::Area(area.clone()))
                }
                (SettingKey::Privacy, SettingValue::Switch(enabled)) => {
                    let url = self.resolve_url(&s.api_domain, "openapi/setDeviceCameraStatus");
                    let params = json!({
                        "token": s.access_token.expose_secret(),
                        "deviceId": serial,
                        "channelId": "0",
                        "enableType": "closeCamera",
                        "enable": enabled,
                        "status": if *enabled { "closeCamera" } else { "openCamera" }
                    });
                    let _: serde_json::Value = self
                        .post_endpoint(&url, &s.app_id, s.app_secret.expose_secret(), params)
                        .await?;
                    Ok(SettingValue::Switch(*enabled))
                }
                (SettingKey::HumanDetection, SettingValue::Switch(enabled)) => {
                    let url = self.resolve_url(&s.api_domain, "openapi/setDeviceCameraStatus");
                    let params = json!({
                        "token": s.access_token.expose_secret(),
                        "deviceId": serial,
                        "channelId": "0",
                        "enableType": "headerDetect",
                        "enable": enabled
                    });
                    let _: serde_json::Value = self
                        .post_endpoint(&url, &s.app_id, s.app_secret.expose_secret(), params)
                        .await?;
                    Ok(SettingValue::Switch(*enabled))
                }
                (SettingKey::VehicleDetection, SettingValue::Switch(enabled)) => {
                    let url = self.resolve_url(&s.api_domain, "openapi/setDeviceCameraStatus");
                    let params = json!({
                        "token": s.access_token.expose_secret(),
                        "deviceId": serial,
                        "channelId": "0",
                        "enableType": "aiCar",
                        "enable": enabled
                    });
                    let _: serde_json::Value = self
                        .post_endpoint(&url, &s.app_id, s.app_secret.expose_secret(), params)
                        .await?;
                    Ok(SettingValue::Switch(*enabled))
                }
                (SettingKey::Siren, SettingValue::Switch(active)) => {
                    let endpoint = if *active {
                        "openapi/sirenStart"
                    } else {
                        "openapi/sirenStop"
                    };
                    let url = self.resolve_url(&s.api_domain, endpoint);
                    let mut params = serde_json::Map::new();
                    params.insert("token".into(), json!(s.access_token.expose_secret()));
                    params.insert("deviceId".into(), json!(serial));
                    params.insert("channelId".into(), json!("0"));
                    if *active {
                        params.insert("duration".into(), json!(SIREN_AUTO_STOP.as_secs()));
                    }
                    let _: serde_json::Value = self
                        .post_endpoint(&url, &s.app_id, s.app_secret.expose_secret(), params)
                        .await?;
                    Ok(SettingValue::Switch(*active))
                }
                (SettingKey::AlarmLight, SettingValue::Switch(on)) => {
                    let url = self.resolve_url(&s.api_domain, "openapi/whiteLight");
                    let params = json!({
                        "token": s.access_token.expose_secret(),
                        "deviceId": serial,
                        "channelId": "0",
                        "status": if *on { "on" } else { "off" }
                    });
                    let _: serde_json::Value = self
                        .post_endpoint(&url, &s.app_id, s.app_secret.expose_secret(), params)
                        .await?;
                    Ok(SettingValue::Switch(*on))
                }
                (SettingKey::ImageFlip, SettingValue::Switch(on)) => {
                    let url = self.resolve_url(&s.api_domain, "openapi/modifyFrameReverseStatus");
                    let params = json!({
                        "token": s.access_token.expose_secret(),
                        "deviceId": serial,
                        "channelId": "0",
                        "direction": if *on { "reverse" } else { "normal" }
                    });
                    let _: serde_json::Value = self
                        .post_endpoint(&url, &s.app_id, s.app_secret.expose_secret(), params)
                        .await?;
                    Ok(SettingValue::Switch(*on))
                }
                (SettingKey::NightVision, SettingValue::Mode(mode)) => {
                    let canonical = vendor::canonical_night_vision(mode)
                        .ok_or_else(|| ApiError::Protocol("unknown night vision mode".into()))?;
                    let vendor_mode = vendor::imou_night_vision(canonical)
                        .ok_or_else(|| ApiError::Protocol("unknown night vision mode".into()))?;
                    let url = self.resolve_url(&s.api_domain, "openapi/setNightVisionMode");
                    let params = json!({
                        "token": s.access_token.expose_secret(),
                        "deviceId": serial,
                        "channelId": "0",
                        "mode": vendor_mode
                    });
                    let _: serde_json::Value = self
                        .post_endpoint(&url, &s.app_id, s.app_secret.expose_secret(), params)
                        .await?;
                    Ok(SettingValue::Mode(canonical.to_string()))
                }
                (SettingKey::StatusLed, SettingValue::Switch(on)) => {
                    let url = self.resolve_url(&s.api_domain, "openapi/modifyBreathingLight");
                    let params = json!({
                        "token": s.access_token.expose_secret(),
                        "deviceId": serial,
                        "status": if *on { "on" } else { "off" }
                    });
                    let _: serde_json::Value = self
                        .post_endpoint(&url, &s.app_id, s.app_secret.expose_secret(), params)
                        .await?;
                    Ok(SettingValue::Switch(*on))
                }
                (SettingKey::Tracking, SettingValue::Switch(on)) => {
                    let url = self.resolve_url(&s.api_domain, "openapi/setSmartTracking");
                    let params = json!({
                        "token": s.access_token.expose_secret(),
                        "deviceId": serial,
                        "channelId": "0",
                        "enable": on
                    });
                    let _: serde_json::Value = self
                        .post_endpoint(&url, &s.app_id, s.app_secret.expose_secret(), params)
                        .await?;
                    Ok(SettingValue::Switch(*on))
                }
                _ => Err(ApiError::NotSupported),
            }
        })
    }

    fn alarms<'a>(
        &'a self,
        s: &'a Session,
        serial: Option<&'a str>,
        cursor_time: Option<i64>,
    ) -> BoxFut<'a, Result<Vec<CloudAlarm>, ApiError>> {
        Box::pin(async move {
            let url = self.resolve_url(&s.api_domain, "openapi/getAlarmMessage");
            let now = OffsetDateTime::now_utc().unix_timestamp();
            let start = cursor_time.unwrap_or(now - 3600);
            let mut params = serde_json::Map::new();
            params.insert("token".into(), json!(s.access_token.expose_secret()));
            if let Some(ser) = serial {
                params.insert("deviceId".into(), json!(ser));
                params.insert("channelId".into(), json!("0"));
            }
            params.insert("beginTime".into(), json!(start));
            params.insert("endTime".into(), json!(now));
            params.insert("count".into(), json!(30));

            let data: AlarmListData = self
                .post_endpoint(&url, &s.app_id, s.app_secret.expose_secret(), params)
                .await?;

            let alarms = data
                .alarms
                .into_iter()
                .map(|a| {
                    let at = OffsetDateTime::from_unix_timestamp(a.time)
                        .ok()
                        .and_then(|t| t.format(&Rfc3339).ok())
                        .unwrap_or_else(|| {
                            OffsetDateTime::now_utc()
                                .format(&Rfc3339)
                                .unwrap_or_default()
                        });
                    CloudAlarm {
                        id: a.alarm_id,
                        serial: a.device_id,
                        raw_kind: a.alarm_type,
                        at,
                        pic_url: a.pic_url,
                    }
                })
                .collect();
            Ok(alarms)
        })
    }

    fn alarm_picture<'a>(
        &'a self,
        _s: &'a Session,
        url: &'a str,
    ) -> BoxFut<'a, Result<AlarmPicture, ApiError>> {
        Box::pin(async move {
            let parsed = self.check_picture_url(url)?;
            let mime = if parsed.path().to_ascii_lowercase().ends_with(".png") {
                "image/png"
            } else {
                "image/jpeg"
            };
            let bytes = self.fetch_picture(parsed).await?;
            Ok(AlarmPicture { mime, bytes })
        })
    }

    fn reboot<'a>(&'a self, s: &'a Session, serial: &'a str) -> BoxFut<'a, Result<(), ApiError>> {
        Box::pin(self.reboot_impl(s, serial))
    }

    fn storage<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
    ) -> BoxFut<'a, Result<Vec<StorageCard>, ApiError>> {
        Box::pin(self.storage_impl(s, serial))
    }

    fn cloud_records<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        begin: i64,
        end: i64,
    ) -> BoxFut<'a, Result<Vec<CloudRecord>, ApiError>> {
        Box::pin(self.cloud_records_impl(s, serial, begin, end))
    }
}

fn ambiguous_collection() -> ApiError {
    ApiError::Vendor {
        code: "PRESET_AMBIGUOUS".into(),
        msg: "several preset points share this name, so the cloud cannot address one".into(),
    }
}

/// The name of collection point `id`, only when no other point shares it: the cloud's rename and
/// delete take a name, so a shared name could hit the wrong point.
fn unique_collection_name(presets: &[CloudPreset], id: u32) -> Result<String, ApiError> {
    let name = presets
        .iter()
        .find(|p| p.index == id)
        .map(|p| p.name.clone())
        .ok_or_else(|| ApiError::Vendor {
            code: "DV1002".into(),
            msg: "collection point not found".into(),
        })?;
    if presets.iter().filter(|p| p.name == name).count() > 1 {
        return Err(ambiguous_collection());
    }
    Ok(name)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "test code")]
    use super::*;

    use std::io;
    use std::net::IpAddr;

    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn cloud() -> HttpApi {
        HttpApi::new().unwrap()
    }

    fn cloud_resolving_to(ip: &str) -> HttpApi {
        let ip: IpAddr = ip.parse().unwrap();
        let dns = PublicOnlyDns::with_lookup(move |_| async move { Ok(vec![ip]) });
        HttpApi::build_with_dns(BaseHost::Cloud, REQUEST_TIMEOUT, dns).unwrap()
    }

    const UNUSABLE: &str = "unexpected cloud response: alarm picture URL is not usable";
    const FETCH_FAILED: &str = "cloud unreachable: alarm picture fetch failed";

    /// `fetch_picture` does not check its first URL (`alarm_picture` does), so a test can
    /// start at a plain `http` mock server and see what the Cloud rules do with its replies.
    #[tokio::test]
    async fn cloud_mode_refuses_a_redirect_to_a_private_host() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/start.jpg"))
            .respond_with(
                ResponseTemplate::new(302).insert_header("location", "https://10.0.0.5/inner.jpg"),
            )
            .mount(&server)
            .await;
        let start = reqwest::Url::parse(&format!("{}/start.jpg", server.uri())).unwrap();
        let err = cloud().fetch_picture(start).await.unwrap_err();
        assert_eq!(err.to_string(), UNUSABLE);
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn cloud_mode_refuses_a_redirect_to_a_downgraded_or_local_name() {
        let server = MockServer::start().await;
        for (i, target) in [
            "http://pic.example.com/a.jpg",
            "https://localhost.localdomain/a.jpg",
            "https://nas.lan/a.jpg",
            "https://nas.home.arpa/a.jpg",
            "https://[::127.0.0.1]/a.jpg",
            "https://[64:ff9b::7f00:1]/a.jpg",
            "https://198.18.0.1/a.jpg",
        ]
        .into_iter()
        .enumerate()
        {
            Mock::given(method("GET"))
                .and(path(format!("/r{i}.jpg")))
                .respond_with(ResponseTemplate::new(302).insert_header("location", target))
                .mount(&server)
                .await;
            let start = reqwest::Url::parse(&format!("{}/r{i}.jpg", server.uri())).unwrap();
            let err = cloud().fetch_picture(start).await.unwrap_err();
            assert_eq!(err.to_string(), UNUSABLE, "{target}");
        }
    }

    #[tokio::test]
    async fn cloud_mode_never_connects_to_a_name_that_resolves_to_a_private_address() {
        // The listener is on loopback, and the name is told to resolve there: the fetch must
        // fail at the resolver, so the listener sees no connection.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let api = cloud_resolving_to("127.0.0.1");
        let url = reqwest::Url::parse(&format!("http://rebind.example.com:{port}/p.jpg")).unwrap();
        let err = api.fetch_picture(url).await.unwrap_err();
        // Same error as a refused URL, not a network failure the host might retry.
        assert_eq!(err.to_string(), UNUSABLE);
        assert!(matches!(err, ApiError::Protocol(_)), "{err}");
        let accepted = tokio::time::timeout(Duration::from_millis(200), listener.accept()).await;
        assert!(accepted.is_err(), "the listener was reached");
    }

    #[tokio::test]
    async fn a_failed_lookup_is_a_fixed_error_too() {
        let dns = PublicOnlyDns::with_lookup(|_| async { Err(io::Error::other("no such host")) });
        let api = HttpApi::build_with_dns(BaseHost::Cloud, REQUEST_TIMEOUT, dns).unwrap();
        let url = reqwest::Url::parse("http://pic.example.com:9/p.jpg").unwrap();
        let err = api.fetch_picture(url).await.unwrap_err();
        assert_eq!(err.to_string(), FETCH_FAILED);
    }

    #[test]
    fn a_redirect_is_held_to_the_same_rules_as_the_first_url() {
        let api = cloud();
        let from = reqwest::Url::parse("https://pic.example.com/a.jpg").unwrap();
        let ok = api.redirect_target(&from, "/b.jpg?sig=1").unwrap();
        assert_eq!(ok.as_str(), "https://pic.example.com/b.jpg?sig=1");
        for bad in [
            "http://pic.example.com/b.jpg",
            "https://127.0.0.1/b.jpg",
            "https://192.168.0.10/b.jpg",
            "https://169.254.169.254/",
            "https://localhost/b.jpg",
            "//[::1]/b.jpg",
            "https://pic.example.com@127.0.0.1/b.jpg",
            "https://localhost.localdomain/b.jpg",
            "https://nas.lan/b.jpg",
            "https://nas.home.arpa/b.jpg",
            "https://[::10.0.0.1]/b.jpg",
            "https://[2002:c0a8:101::1]/b.jpg",
        ] {
            let err = api.redirect_target(&from, bad).unwrap_err();
            assert_eq!(
                err.to_string(),
                "unexpected cloud response: alarm picture URL is not usable",
                "{bad}"
            );
        }
    }

    #[test]
    fn a_public_https_picture_url_is_accepted() {
        let api = cloud();
        for good in [
            "https://pic.example.com/a.jpg?sig=1",
            "https://8.8.8.8/a.jpg",
            "https://[2606:4700::1111]/a.png",
        ] {
            assert!(api.check_picture_url(good).is_ok(), "{good}");
        }
    }
}
