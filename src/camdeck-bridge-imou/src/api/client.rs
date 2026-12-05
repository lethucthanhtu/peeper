//! HTTP client implementation of [`CloudApi`] for Imou Open Platform.
//!
//! Handles request signing, token lifecycle and caching, error mapping, and rate limits.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use camdeck_bridge::proto::methods::{SettingKey, SettingValue, StorageCard};
use secrecy::ExposeSecret;
use serde::de::DeserializeOwned;
use serde_json::json;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use uuid::Uuid;

use super::models::{
    AlarmListData, ApiResponse, ApiResult, CollectionData, DeviceListData, ImouDeviceItem,
    SystemHeader, TokenData,
};
use super::sign::sign_request;
use super::{
    AlarmPicture, ApiError, BoxFut, CloudAlarm, CloudApi, CloudChannel, CloudDevice, CloudPreset,
    CloudRecord, DAILY_TOKEN_LIMIT, DEFAULT_API_HOST, Session, account_id_for,
};

mod cloud;
mod maintenance;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_PICTURE_BYTES: usize = 2 * 1024 * 1024; // the `events.picture` cap in docs/bridge-protocol.md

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
        let base = base.trim().trim_end_matches('/');
        if !(base.starts_with("http://") || base.starts_with("https://")) {
            return Err(ApiError::Protocol(
                "base URL must start with http:// or https://".into(),
            ));
        }
        Self::build(BaseHost::Fixed(base.to_string()), timeout)
    }

    fn build(base: BaseHost, timeout: Duration) -> Result<Self, ApiError> {
        let client = reqwest::Client::builder()
            .timeout(timeout)
            .connect_timeout(CONNECT_TIMEOUT)
            .build()
            .map_err(|e| ApiError::Offline(e.to_string()))?;
        Ok(Self { client, base })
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

        let mut date_lock = session
            .daily_token_reset_date
            .lock()
            .unwrap_or_else(|e| e.into_inner());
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

        let envelope: ApiResponse<R> = resp
            .json()
            .await
            .map_err(|e| ApiError::Protocol(format!("invalid JSON envelope: {e}")))?;

        map_api_result(envelope.result)
    }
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
                    let mode = crate::settings::canonical_night_vision(raw).ok_or_else(|| {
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
                    crate::settings::parse_alarm_region(&data)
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
                    let region = crate::settings::region_string(area)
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
                        params.insert("duration".into(), json!(30));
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
                (SettingKey::NightVision, SettingValue::Mode(mode)) => {
                    let canonical = crate::settings::canonical_night_vision(mode)
                        .ok_or_else(|| ApiError::Protocol("unknown night vision mode".into()))?;
                    let vendor_mode = crate::settings::imou_night_vision(canonical)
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
            let resp = self
                .client
                .get(url)
                .send()
                .await
                .map_err(|e| ApiError::Offline(e.to_string()))?;

            if !resp.status().is_success() {
                return Err(ApiError::Offline(format!("HTTP status {}", resp.status())));
            }

            let mime = if url.ends_with(".png") {
                "image/png"
            } else {
                "image/jpeg"
            };

            let bytes = resp
                .bytes()
                .await
                .map_err(|e| ApiError::Offline(e.to_string()))?;

            if bytes.len() > MAX_PICTURE_BYTES {
                return Err(ApiError::Protocol("alarm picture exceeds 2 MB".into()));
            }

            Ok(AlarmPicture {
                mime,
                bytes: bytes.to_vec(),
            })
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
