//! HTTP client for the EZVIZ cloud API (`CloudApi` over reqwest + rustls/ring).
//!
//! Secrets: the password is sent only as lowercase MD5 hex, session ids travel in
//! a sensitive header, and no error text ever carries a URL, a form body or a
//! response body. Every host that receives a session id passed the EZVIZ-domain
//! check in `region.rs`.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use camdeck_bridge::proto::methods::SecretValue;
use camdeck_bridge_sdk::http::{CONNECT_TIMEOUT, REQUEST_TIMEOUT, fixed_base_url};
use camdeck_bridge_sdk::lock;
use md5::{Digest, Md5};
use reqwest::header::HeaderValue;
use reqwest::{Client, Method, RequestBuilder, StatusCode, redirect};
use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use serde_json::Value;
use uuid::Uuid;

use super::dns::PublicOnlyDns;
use super::picture_crypto;
use super::region;
use super::wire::{
    LoginPayload, PagelistPayload, RefreshPayload, UnifiedMsgPayload, cloud_message,
    cloud_msg_detail, describe_shape, key_names, meta_code, supports_ptz, usable_ip,
};
use super::{
    AlarmPicture, ApiError, BoxFut, CaptchaImage, CloudAlarm, CloudApi, CloudArea, CloudDevice,
    CloudOptionals, CloudPreset, CloudStorage, CloudSwitch, CloudVideo, IotFeatureTarget,
    LoginOutcome, LoginRequest, PAGE_SIZE, PTZ_SPEED_MAX, PTZ_SPEED_MIN, PtzAction, PtzDirection,
    Session,
};

mod cloud;
mod controls;
mod maintenance;
mod presets;

const USER_AGENT: &str = "okhttp/3.12.1";

/// Region redirects (code 1100) followed during one login.
const MAX_LOGIN_ATTEMPTS: usize = 3;
const PAGE_LIMIT: u32 = 30;
const MAX_PAGES: u32 = 50;

/// `msgType` of a login that carries a verification code. pyezvizapi pairs the
/// `/v3/sms/nologin/checkcode` endpoint with channel 3 (code sent by e-mail).
const MFA_LOGIN_CHANNEL: &str = "3";
/// Base64 of "Hassio", the client name pyezvizapi sends as `cuName`.
const CU_NAME: &str = "SGFzc2lv";

const LOGIN_PATH: &str = "/v3/users/login/v5";
const SEND_CODE_PATH: &str = "/v3/sms/nologin/checkcode";
/// The send-code call that carries an `imageCode`; the legacy one above has no such field.
const SEND_CODE_WITH_IMAGE_PATH: &str = "/v3/users/checkcode/mt/unlogin/v5";
const CAPTCHA_PATH: &str = "/v3/captcha";
/// A JSON API reply larger than this is refused (device pages are a few KB).
const MAX_API_REPLY_BYTES: usize = 4 << 20;
/// Larger challenge images are refused.
const MAX_CAPTCHA_BYTES: usize = 1 << 20;
const REFRESH_PATH: &str = "/v3/apigateway/login";
const LOGOUT_PATH: &str = "/v3/users/logout/v2";
const PAGELIST_PATH: &str = "/v3/userdevices/v1/resources/pagelist";
/// `ezviz-alarms.md` §1.2. Field names beyond the envelope are not confirmed against a
/// live account; [`UnifiedMsgPayload`] degrades unreadable items to "skip", never a panic.
const UNIFIEDMSG_LIST_PATH: &str = "/v3/unifiedmsg/list";
/// Message type pyEzvizApi sends by default (`stype=92`, the alarm messages). Without it
/// the server answers with an error body that has no result code.
const UNIFIEDMSG_STYPE: &str = "92";
/// A still picture larger than this is refused (bp §8: `events.picture` is capped at 2 MB
/// decoded; base64 adds roughly a third, so the raw HTTP body cap is set higher).
const MAX_ALARM_PICTURE_BYTES: usize = 3 << 20;

/// Headers the official client sends on every call (`sessionId` and
/// `featureCode` are added separately).
const COMMON_HEADERS: [(&str, &str); 10] = [
    ("clientType", "3"),
    ("osVersion", ""),
    ("clientVersion", ""),
    ("netType", "WIFI"),
    ("customno", "1000001"),
    ("ssid", ""),
    ("clientNo", "web_site"),
    ("appId", "ys7"),
    ("language", "en_GB"),
    ("lang", "en"),
];

/// Environment variable that turns the unverified cloud preset rename, goto and clear on (the
/// read-only list is always on).
pub const CLOUD_PRESETS_ENV: &str = "CAMDECK_EZVIZ_CLOUD_PRESETS";

/// Whether the value of [`CLOUD_PRESETS_ENV`] switches the gate on: only `1` or `true`.
pub fn cloud_presets_flag(value: Option<&str>) -> bool {
    value.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true"))
}

/// Installs the `ring` crypto provider for rustls. Idempotent: a provider that is
/// already installed is kept.
pub fn install_crypto_provider() {
    let _ = rustls::crypto::ring::default_provider().install_default();
}

enum Base {
    /// `https://{host}{path}` with the host chosen per account.
    Cloud,
    /// `{base}{path}` for every call (tests).
    Fixed(String),
}

pub struct HttpApi {
    client: Client,
    /// Fetches alarm pictures from URLs the cloud supplied. Against the real cloud it
    /// resolves names with [`PublicOnlyDns`], so a picture host cannot resolve to this
    /// machine or the LAN; API calls (`client`) keep the system resolver. With a fixed base
    /// URL it is `client`.
    picture_client: Client,
    base: Base,
    /// Host each account's login ended on, so `send_mfa_code` reaches the region
    /// found by a redirect. Keyed by lowercase account.
    login_hosts: Mutex<HashMap<String, String>>,
    /// Opt-in gate for the unverified legacy cloud preset list, rename, goto and clear
    /// (`presets.rs`). Off: every preset call answers `NotSupported` without sending a request,
    /// and no camera reports presets.
    cloud_presets: bool,
}

impl HttpApi {
    /// Talks to the real EZVIZ hosts. The cloud preset gate follows [`CLOUD_PRESETS_ENV`].
    pub fn new() -> Result<Self, ApiError> {
        let api = Self::build(Base::Cloud, REQUEST_TIMEOUT)?;
        let flag = std::env::var(CLOUD_PRESETS_ENV).ok();
        Ok(api.with_cloud_presets(cloud_presets_flag(flag.as_deref())))
    }

    /// Turns the unverified legacy cloud preset rename, goto and clear on or off
    /// (default off). On, a camera with PTZ reports `presets` so the host can list, rename,
    /// move to and remove them; saving a new position stays unsupported either way.
    #[must_use]
    pub fn with_cloud_presets(mut self, on: bool) -> Self {
        self.cloud_presets = on;
        self
    }

    /// Whether the cloud preset gate is on.
    pub fn cloud_presets_enabled(&self) -> bool {
        self.cloud_presets
    }

    /// Sends every request to `base` (for example a wiremock server), keeping the
    /// request paths. No real host is contacted.
    pub fn with_base_url(base: &str) -> Result<Self, ApiError> {
        Self::with_base_url_and_timeout(base, REQUEST_TIMEOUT)
    }

    /// Like [`HttpApi::with_base_url`] with a custom request timeout.
    pub fn with_base_url_and_timeout(base: &str, timeout: Duration) -> Result<Self, ApiError> {
        let base = fixed_base_url(base).ok_or_else(|| {
            ApiError::Protocol("base URL must start with http:// or https://".into())
        })?;
        Self::build(Base::Fixed(base), timeout)
    }

    fn build(base: Base, timeout: Duration) -> Result<Self, ApiError> {
        Self::build_with_dns(base, timeout, PublicOnlyDns::system())
    }

    /// [`HttpApi::build`] with the resolver the cloud picture client uses (tests pass a fake).
    fn build_with_dns(
        base: Base,
        timeout: Duration,
        picture_dns: PublicOnlyDns,
    ) -> Result<Self, ApiError> {
        install_crypto_provider();
        let builder = || {
            Client::builder()
                .tls_backend_rustls()
                .user_agent(USER_AGENT)
                .timeout(timeout)
                .connect_timeout(CONNECT_TIMEOUT)
                .redirect(redirect::Policy::none())
        };
        let unbuilt = |_| ApiError::Protocol("HTTP client could not be built".into());
        let client = builder().build().map_err(unbuilt)?;
        let picture_client = match base {
            // `no_proxy` is load-bearing: with a system proxy the proxy resolves the target
            // itself, so `PublicOnlyDns` would never see the name.
            Base::Cloud => builder()
                .no_proxy()
                .dns_resolver(picture_dns)
                .build()
                .map_err(unbuilt)?,
            Base::Fixed(_) => client.clone(),
        };
        Ok(Self {
            client,
            picture_client,
            base,
            login_hosts: Mutex::new(HashMap::new()),
            cloud_presets: false,
        })
    }

    fn builder(
        &self,
        method: Method,
        host: &str,
        path: &str,
        feature_code: &str,
        session_id: Option<&SecretString>,
    ) -> Result<RequestBuilder, ApiError> {
        let url = match &self.base {
            Base::Cloud => format!("https://{host}{path}"),
            Base::Fixed(base) => format!("{base}{path}"),
        };
        let mut session_header = match session_id {
            Some(id) => HeaderValue::from_str(id.expose_secret())
                .map_err(|_| ApiError::Protocol("session id is not a valid header value".into()))?,
            None => HeaderValue::from_static(""),
        };
        session_header.set_sensitive(true);
        let mut rb = self
            .client
            .request(method, url)
            .header("featureCode", feature_code)
            .header("sessionId", session_header);
        for (name, value) in COMMON_HEADERS {
            rb = rb.header(name, value);
        }
        Ok(rb)
    }

    /// Host that receives a session's calls. Re-checked on every call so a
    /// tampered stored `api_domain` cannot send the session id to a foreign host.
    fn session_host(session: &Session) -> Result<String, ApiError> {
        region::validated_host(&session.api_domain)
            .ok_or_else(|| ApiError::Protocol("session API domain is not an EZVIZ host".into()))
    }

    fn remember_login_host(&self, account: &str, host: &str) {
        let mut hosts = lock(&self.login_hosts);
        hosts.insert(account.trim().to_lowercase(), host.to_string());
    }

    fn login_host(&self, req: &LoginRequest) -> String {
        let hosts = lock(&self.login_hosts);
        match hosts.get(&req.account.trim().to_lowercase()) {
            Some(host) => host.clone(),
            None => region::host_for(req.region.as_deref()),
        }
    }

    async fn exec_raw(&self, rb: RequestBuilder) -> Result<(StatusCode, Vec<u8>), ApiError> {
        self.exec_capped(rb, MAX_API_REPLY_BYTES).await
    }

    /// Like an uncapped read, but stops reading once the body passes `max` bytes, so
    /// an oversized reply is refused without buffering it.
    async fn exec_capped(
        &self,
        rb: RequestBuilder,
        max: usize,
    ) -> Result<(StatusCode, Vec<u8>), ApiError> {
        let fetched = self.exec_capped_full(rb, max).await?;
        Ok((fetched.status, fetched.body))
    }

    /// [`Self::exec_capped`] that also keeps the content type and the redirect target.
    async fn exec_capped_full(&self, rb: RequestBuilder, max: usize) -> Result<Fetched, ApiError> {
        let too_large = || ApiError::Protocol("reply too large".into());
        let mut response = rb.send().await.map_err(transport_error)?;
        let status = response.status();
        if status == StatusCode::TOO_MANY_REQUESTS {
            return Err(ApiError::RateLimited);
        }
        let header = |name| {
            response
                .headers()
                .get(name)
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned)
        };
        let content_type = header(reqwest::header::CONTENT_TYPE).map(|v| clean_mime(&v));
        let location = header(reqwest::header::LOCATION);
        if response
            .content_length()
            .is_some_and(|len| len > max as u64)
        {
            return Err(too_large());
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(transport_error)? {
            if body.len() + chunk.len() > max {
                return Err(too_large());
            }
            body.extend_from_slice(&chunk);
        }
        Ok(Fetched {
            status,
            content_type,
            location,
            hops: 0,
            body,
        })
    }

    async fn exec(&self, rb: RequestBuilder) -> Result<Reply, ApiError> {
        let (status, bytes) = self.exec_raw(rb).await?;
        let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        Ok(Reply { status, body })
    }

    /// An authorised call: HTTP 401 or result code 401/403 is `SessionExpired`,
    /// any other non-200 code is mapped by [`map_code`]. Returns the JSON body.
    async fn authorised(&self, rb: RequestBuilder) -> Result<Value, ApiError> {
        let reply = self.exec(rb).await?;
        if reply.status == StatusCode::UNAUTHORIZED {
            return Err(ApiError::SessionExpired);
        }
        match reply.code()? {
            200 => Ok(reply.body),
            401 | 403 => Err(ApiError::SessionExpired),
            other => Err(map_code(other)),
        }
    }

    /// Like [`Self::authorised`] for a call whose reply is parsed by the caller: it keeps the
    /// HTTP reply and says at warn, in the bridge log, why the cloud refused (the app only
    /// ever shows "vendor error"). `what` names the call; no id, URL or value is logged.
    async fn read_reply(&self, rb: RequestBuilder, what: &'static str) -> Result<Reply, ApiError> {
        let reply = match self.exec(rb).await {
            Ok(r) => r,
            Err(e) => {
                log_refusal(what, None, &Value::Null, &e);
                return Err(e);
            }
        };
        let outcome = if reply.status == StatusCode::UNAUTHORIZED {
            Err(ApiError::SessionExpired)
        } else {
            reply.code().and_then(|c| match c {
                200 => Ok(()),
                401 | 403 => Err(ApiError::SessionExpired),
                other => Err(map_code(other)),
            })
        };
        match outcome {
            Ok(()) => Ok(reply),
            Err(e) => {
                log_refusal(what, Some(reply.status), &reply.body, &e);
                Err(e)
            }
        }
    }

    async fn login_once(&self, host: &str, req: &LoginRequest) -> Result<Reply, ApiError> {
        let password_hash = md5_hex(req.password.expose_secret());
        let sms_code = req.sms_code.as_ref().map(|c| c.expose_secret());
        let mut form = vec![
            ("account", req.account.as_str()),
            ("password", password_hash.as_str()),
            ("featureCode", req.feature_code.as_str()),
            (
                "msgType",
                if sms_code.is_some() {
                    MFA_LOGIN_CHANNEL
                } else {
                    "0"
                },
            ),
            (
                "bizType",
                if sms_code.is_some() {
                    "TERMINAL_BIND"
                } else {
                    ""
                },
            ),
            ("cuName", CU_NAME),
        ];
        if let Some(code) = sms_code {
            form.push(("smsCode", code));
        }
        if let Some(code) = &req.image_code {
            form.push(("imageCode", code.expose_secret()));
        }
        let rb = self
            .builder(Method::POST, host, LOGIN_PATH, &req.feature_code, None)?
            .form(&form);
        self.exec(rb).await
    }

    async fn login_impl(&self, req: &LoginRequest) -> Result<LoginOutcome, ApiError> {
        let mut host = region::host_for(req.region.as_deref());
        for _ in 0..MAX_LOGIN_ATTEMPTS {
            self.remember_login_host(&req.account, &host);
            let reply = self.login_once(&host, req).await?;
            match reply.code()? {
                200 => {
                    return session_from_login(reply.body, &host, &req.feature_code)
                        .map(LoginOutcome::Session);
                }
                1100 => host = redirect_host(reply.body)?,
                6002 => return Ok(LoginOutcome::MfaRequired),
                1011 | 1012 => return Err(ApiError::MfaWrong),
                1013 | 1014 | 1226 => return Err(ApiError::Auth),
                1015 | 1101 | 1141 => return Err(ApiError::CaptchaRequired),
                other => return Err(map_code(other)),
            }
        }
        Err(ApiError::Protocol("too many region redirects".into()))
    }

    /// Without an image code this is the legacy call; with one it is the call that
    /// carries the answer to `GET /v3/captcha` (pyezvizapi `_send_code_request`).
    async fn send_mfa_code_impl(&self, req: &LoginRequest) -> Result<(), ApiError> {
        let host = self.login_host(req);
        let rb = match &req.image_code {
            None => self
                .builder(Method::POST, &host, SEND_CODE_PATH, &req.feature_code, None)?
                .form(&[("from", req.account.as_str()), ("bizType", "TERMINAL_BIND")]),
            Some(image_code) => self
                .builder(
                    Method::POST,
                    &host,
                    SEND_CODE_WITH_IMAGE_PATH,
                    &req.feature_code,
                    None,
                )?
                .form(&[
                    ("from", req.account.as_str()),
                    ("bizType", "TERMINAL_BIND"),
                    ("msgType", MFA_LOGIN_CHANNEL),
                    ("imageCode", image_code.expose_secret()),
                ]),
        };
        let reply = self.exec(rb).await?;
        match reply.code()? {
            200 => Ok(()),
            1101 | 1141 => Err(ApiError::CaptchaRequired),
            other => Err(map_code(other)),
        }
    }

    /// `GET /v3/captcha` answers with the image itself. The cloud ties the challenge
    /// to account and feature code, so the follow-up call must reuse both.
    async fn captcha_impl(&self, req: &LoginRequest) -> Result<CaptchaImage, ApiError> {
        let host = self.login_host(req);
        let rb = self
            .builder(Method::GET, &host, CAPTCHA_PATH, &req.feature_code, None)?
            .query(&[
                ("account", req.account.as_str()),
                ("featureCode", req.feature_code.as_str()),
            ]);
        let (status, bytes) = self.exec_capped(rb, MAX_CAPTCHA_BYTES).await?;
        if status == StatusCode::OK
            && let Some(mime) = image_mime(&bytes)
        {
            return Ok(CaptchaImage { mime, bytes });
        }
        let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        match (Reply { status, body }).code()? {
            200 => Err(ApiError::Protocol(
                "captcha reply is not a PNG or JPEG".into(),
            )),
            other => Err(map_code(other)),
        }
    }

    async fn refresh_impl(&self, session: &Session) -> Result<Session, ApiError> {
        let host = Self::session_host(session)?;
        let rb = self
            .builder(
                Method::PUT,
                &host,
                REFRESH_PATH,
                &session.feature_code,
                Some(&session.session_id),
            )?
            .form(&[
                (
                    "refreshSessionId",
                    session.refresh_session_id.expose_secret(),
                ),
                ("featureCode", session.feature_code.as_str()),
            ]);
        let reply = self.exec(rb).await?;
        if reply.status == StatusCode::UNAUTHORIZED {
            return Err(ApiError::Auth);
        }
        match reply.code()? {
            200 => {}
            401 | 403 => return Err(ApiError::Auth),
            other => return Err(map_code(other)),
        }
        let payload = RefreshPayload::deserialize(reply.body)
            .map_err(|_| ApiError::Protocol("unreadable refresh response".into()))?;
        let info = payload.session_info.unwrap_or_default();
        let Some(session_id) = non_empty(info.session_id) else {
            return Err(ApiError::Protocol(
                "refresh response without session".into(),
            ));
        };
        // The cloud rotates the refresh id; keep the old one if it is not repeated.
        let refresh_session_id = match non_empty(info.refresh_session_id) {
            Some(id) => SecretString::from(id),
            None => session.refresh_session_id.clone(),
        };
        Ok(Session {
            session_id: SecretString::from(session_id),
            refresh_session_id,
            api_domain: session.api_domain.clone(),
            feature_code: session.feature_code.clone(),
        })
    }

    async fn logout_impl(&self, session: &Session) -> Result<(), ApiError> {
        let host = Self::session_host(session)?;
        let rb = self.builder(
            Method::DELETE,
            &host,
            LOGOUT_PATH,
            &session.feature_code,
            Some(&session.session_id),
        )?;
        let reply = self.exec(rb).await?;
        // A session that is already gone is as good as logged out.
        if reply.status == StatusCode::UNAUTHORIZED {
            return Ok(());
        }
        match reply.code()? {
            200 | 401 | 403 => Ok(()),
            other => Err(map_code(other)),
        }
    }

    async fn devices_impl(&self, session: &Session) -> Result<Vec<CloudDevice>, ApiError> {
        let host = Self::session_host(session)?;
        let mut devices = Vec::new();
        for page_no in 0..MAX_PAGES {
            let page = self
                .pagelist_page(
                    session,
                    &host,
                    page_no,
                    "CONNECTION,STATUS,SWITCH,WIFI,FEATURE_INFO,CLOUD",
                )
                .await?;
            let has_next = page.page.as_ref().is_some_and(|p| p.has_next);
            for info in page.device_infos {
                let Some(serial) = non_empty(info.serial) else {
                    continue;
                };
                let local_ip = page
                    .wifi
                    .get(&serial)
                    .and_then(|w| usable_ip(w.address.as_deref()))
                    .or_else(|| {
                        page.connection
                            .get(&serial)
                            .and_then(|c| usable_ip(c.local_ip.as_deref()))
                    });
                let wifi_signal = page
                    .wifi
                    .get(&serial)
                    .and_then(|w| w.signal)
                    .map(|v| u8::try_from(v.clamp(0, 100)).unwrap_or(0));
                let ptz = supports_ptz(info.support_ext.as_ref());
                devices.push(CloudDevice {
                    name: non_empty(info.name).unwrap_or_else(|| serial.clone()),
                    model: non_empty(info.device_type)
                        .or_else(|| non_empty(info.device_sub_category)),
                    firmware: non_empty(info.version),
                    online: info.status == Some(1),
                    ptz,
                    tap_to_point: ptz,
                    // The cloud does not say whether a camera has presets, so with the gate on
                    // every PTZ camera reports them (the rpc layer refuses `ptz.presets.*`
                    // otherwise, which would make the gated list unreachable). A camera
                    // without presets answers an empty list. Off, nothing is claimed.
                    presets: self.cloud_presets && ptz,
                    local_ip,
                    controls: controls::from_page(
                        info.support_ext.as_ref(),
                        page.switch.get(&serial),
                        page.status.get(&serial),
                        page.feature_info.get(&serial),
                    ),
                    wifi_signal,
                    cloud_plan: super::wire::cloud_plan_active(page.cloud.get(&serial)),
                    serial,
                });
            }
            if !has_next {
                return Ok(devices);
            }
        }
        Err(ApiError::Protocol(format!(
            "device list is longer than {MAX_PAGES} pages"
        )))
    }

    /// One page of the device list with the given `filter` sections.
    async fn pagelist_page(
        &self,
        session: &Session,
        host: &str,
        page_no: u32,
        filter: &str,
    ) -> Result<PagelistPayload, ApiError> {
        let offset = (page_no * PAGE_LIMIT).to_string();
        let limit = PAGE_LIMIT.to_string();
        let rb = self
            .builder(
                Method::GET,
                host,
                PAGELIST_PATH,
                &session.feature_code,
                Some(&session.session_id),
            )?
            .query(&[
                ("groupId", "-1"),
                ("limit", limit.as_str()),
                ("offset", offset.as_str()),
                ("filter", filter),
            ]);
        let body = self.authorised(rb).await?;
        PagelistPayload::deserialize(body)
            .map_err(|_| ApiError::Protocol("unreadable device list".into()))
    }

    async fn ptz_impl(
        &self,
        session: &Session,
        serial: &str,
        dir: PtzDirection,
        action: PtzAction,
        speed: u8,
    ) -> Result<(), ApiError> {
        if !valid_serial(serial) {
            return Err(ApiError::Protocol("invalid device serial".into()));
        }
        let host = Self::session_host(session)?;
        let command = match dir {
            PtzDirection::Up => "UP",
            PtzDirection::Down => "DOWN",
            PtzDirection::Left => "LEFT",
            PtzDirection::Right => "RIGHT",
        };
        let action = match action {
            PtzAction::Start => "START",
            PtzAction::Stop => "STOP",
        };
        let speed = speed.clamp(PTZ_SPEED_MIN, PTZ_SPEED_MAX).to_string();
        let uuid = Uuid::new_v4().to_string();
        let path = format!("/v3/devices/{serial}/ptzControl");
        let rb = self
            .builder(
                Method::PUT,
                &host,
                &path,
                &session.feature_code,
                Some(&session.session_id),
            )?
            .form(&[
                ("command", command),
                ("action", action),
                ("channelNo", "1"),
                ("speed", speed.as_str()),
                ("uuid", uuid.as_str()),
                ("serial", serial),
            ]);
        match self.authorised(rb).await {
            Ok(_) => Ok(()),
            // 2009 is "device not reachable" on the other device calls.
            Err(ApiError::Vendor { code }) if code == "2009" => Err(ApiError::DeviceOffline),
            Err(e) => Err(e),
        }
    }

    /// One `GET /v3/unifiedmsg/list` request; `endTime` only when given (numeric).
    async fn alarm_request(
        &self,
        session: &Session,
        date: &str,
        end_time: Option<&str>,
    ) -> Result<Reply, ApiError> {
        let host = Self::session_host(session)?;
        let limit = PAGE_SIZE.to_string();
        let mut query = vec![
            ("stype", UNIFIEDMSG_STYPE),
            ("limit", limit.as_str()),
            ("date", date),
        ];
        if let Some(end) = end_time {
            query.push(("endTime", end));
        }
        let rb = self
            .builder(
                Method::GET,
                &host,
                UNIFIEDMSG_LIST_PATH,
                &session.feature_code,
                Some(&session.session_id),
            )?
            .query(&query);
        self.exec(rb).await
    }

    /// `GET /v3/unifiedmsg/list` (recon `ezviz-alarms.md` §1.2): one account-wide page
    /// of day `date`, newest first, older than `end_time` (a numeric cursor,
    /// [`CloudAlarm::page_cursor`]) when given. The query is pyEzvizApi `get_device_messages_list`'s.
    async fn alarms_impl(
        &self,
        session: &Session,
        date: &str,
        end_time: Option<&str>,
    ) -> Result<Vec<CloudAlarm>, ApiError> {
        // The cloud parses `endTime` as a number: an empty or text value fails with
        // HTTP 400 `NumberFormatException` (seen live). The newest page leaves it out;
        // if the cloud then insists on one, it is asked again once with "now" in epoch
        // milliseconds. A non-numeric cursor is never sent.
        let end_time = end_time
            .map(str::trim)
            .filter(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit()));
        let mut reply = self.alarm_request(session, date, end_time).await?;
        if end_time.is_none() && reply.status == StatusCode::BAD_REQUEST {
            let now_ms =
                (time::OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000_000).to_string();
            reply = self.alarm_request(session, date, Some(&now_ms)).await?;
        }
        let code = meta_code(&reply.body);
        let body = match (reply.status, code) {
            (StatusCode::UNAUTHORIZED, _) | (_, Some(401 | 403)) => {
                return Err(ApiError::SessionExpired);
            }
            (_, Some(200)) => reply.body,
            (_, Some(code)) if matches!(map_code(code), ApiError::RateLimited) => {
                return Err(ApiError::RateLimited);
            }
            // Everything the log needs to see why the cloud refused: HTTP status, the
            // cloud's code and its cleaned reason (never an id).
            (status, code) => {
                return Err(ApiError::Protocol(format!(
                    "message list refused: HTTP {}, code {}, {}",
                    status.as_u16(),
                    code.map_or_else(|| "none".to_string(), |c| c.to_string()),
                    cloud_message(&reply.body)
                        .unwrap_or_else(|| format!("keys: {}", key_names(&reply.body))),
                )));
            }
        };
        let payload = UnifiedMsgPayload::deserialize(body)
            .map_err(|_| ApiError::Protocol("unreadable message list".into()))?;
        Ok(payload
            .into_items()
            .into_iter()
            .filter_map(|item| {
                let title = item.display_title();
                let alarm_type = item.alarm_type();
                let at = item.at()?;
                let pic_url = item.picture();
                let id = non_empty(item.msg_id)?;
                let serial = non_empty(item.device_serial)?;
                let raw_kind = alarm_type
                    .or(item.sub_type.filter(|s| !s.is_empty()))
                    .or(item.alert_type)
                    .unwrap_or_default();
                Some(CloudAlarm {
                    id,
                    serial,
                    raw_kind,
                    title,
                    at,
                    pic_url,
                })
            })
            .collect())
    }

    /// The URLs to try for an alarm picture: `Some(urls)` when `url` is a full picture URL
    /// (pre-signed, on a storage host) to fetch as is, `None` for a path on the session's API
    /// host. A protocol-relative `//host/path` is `https`. Only `https` is accepted from the
    /// cloud; tests (a fixed base) may also use plain `http`.
    /// The URLs come back in the order to try: a cloud `http` URL is tried as `https` first
    /// and as `http` only when that connection fails (the signed URL is the only secret on
    /// it; the session id is never sent).
    fn picture_urls(&self, url: &str) -> Result<Option<Vec<reqwest::Url>>, ApiError> {
        let url = url.trim();
        let absolute;
        let url = if url.starts_with("//") {
            absolute = format!("https:{url}");
            absolute.as_str()
        } else {
            url
        };
        if !url.contains("://") {
            return Ok(None);
        }
        let parsed = reqwest::Url::parse(url).map_err(|_| picture_url_unusable())?;
        let fixed = matches!(self.base, Base::Fixed(_));
        let mut urls = Vec::new();
        match parsed.scheme() {
            "https" => {}
            "http" if fixed => {}
            "http" => {
                let mut upgraded = parsed.clone();
                if upgraded.set_scheme("https").is_ok() && upgraded.port() == Some(80) {
                    let _ = upgraded.set_port(None);
                }
                urls.push(upgraded);
            }
            _ => return Err(picture_url_unusable()),
        }
        urls.push(parsed);
        for u in &urls {
            self.check_picture_url(u)?;
        }
        Ok(Some(urls))
    }

    /// A picture URL must name a host; against the real cloud it must not point at this
    /// machine or a private network either (a redirect could otherwise aim the bridge there).
    fn check_picture_url(&self, url: &reqwest::Url) -> Result<(), ApiError> {
        if url.host_str().is_none() {
            return Err(picture_url_unusable());
        }
        if !matches!(self.base, Base::Fixed(_)) && !public_host(url) {
            return Err(picture_url_unusable());
        }
        Ok(())
    }

    /// Fetches the first reachable of `urls`, then follows redirects.
    async fn fetch_picture_urls(&self, urls: Vec<reqwest::Url>) -> Result<Fetched, ApiError> {
        let mut last = ApiError::Protocol("alarm picture URL is not usable".into());
        for u in urls {
            match self
                .exec_capped_full(self.picture_client.get(u.clone()), MAX_ALARM_PICTURE_BYTES)
                .await
            {
                Ok(f) => return self.follow_redirects(f, Some(u)).await,
                // Only a connection that did not work falls back to the next URL.
                Err(e @ (ApiError::Offline(_) | ApiError::Timeout)) => last = e,
                Err(e) => return Err(e),
            }
        }
        Err(last)
    }

    /// Follows up to [`MAX_PICTURE_HOPS`] redirects of a picture fetch. The cloud's storage
    /// hosts answer with a redirect; the client itself never follows one. A hop is fetched
    /// plainly, with no session header, and is held to the same URL rules.
    async fn follow_redirects(
        &self,
        mut fetched: Fetched,
        mut base: Option<reqwest::Url>,
    ) -> Result<Fetched, ApiError> {
        for hop in 0..MAX_PICTURE_HOPS {
            if !fetched.status.is_redirection() {
                return Ok(fetched);
            }
            let next = fetched.location.as_deref().and_then(|loc| {
                reqwest::Url::parse(loc)
                    .ok()
                    .or_else(|| base.as_ref().and_then(|b| b.join(loc).ok()))
            });
            let next = next
                .filter(|u| u.scheme() == "https" || matches!(self.base, Base::Fixed(_)))
                .ok_or_else(|| {
                    ApiError::Protocol(format!(
                        "alarm picture redirect (HTTP {}) has no usable target",
                        fetched.status.as_u16()
                    ))
                })?;
            self.check_picture_url(&next)?;
            fetched = self
                .exec_capped_full(
                    self.picture_client.get(next.clone()),
                    MAX_ALARM_PICTURE_BYTES,
                )
                .await?;
            fetched.hops = hop + 1;
            base = Some(next);
        }
        Ok(fetched)
    }

    /// `events.picture`: fetches the picture and warns, once, why it failed (see
    /// [`PictureTrace`]); the app only ever shows "vendor error".
    async fn alarm_picture_impl(
        &self,
        session: &Session,
        url: &str,
        key: Option<SecretValue>,
    ) -> Result<AlarmPicture, ApiError> {
        let mut trace = PictureTrace::new(url);
        let result = self
            .fetch_alarm_picture(session, url, key, &mut trace)
            .await;
        if let Err(e) = &result {
            trace.warn(e);
        }
        result
    }

    async fn fetch_alarm_picture(
        &self,
        session: &Session,
        url: &str,
        key: Option<SecretValue>,
        trace: &mut PictureTrace,
    ) -> Result<AlarmPicture, ApiError> {
        trace.stage = "url";
        let fetched = match self.picture_urls(url)? {
            // The alarm list hands out a full (pre-signed) storage URL on another host: fetch
            // it plainly, never with the session id or feature code.
            Some(urls) => {
                trace.stage = "fetch";
                self.fetch_picture_urls(urls).await?
            }
            None => {
                let host = Self::session_host(session)?;
                let rb = self.builder(
                    Method::GET,
                    &host,
                    url,
                    &session.feature_code,
                    Some(&session.session_id),
                )?;
                trace.stage = "fetch";
                let base = rb
                    .try_clone()
                    .and_then(|r| r.build().ok())
                    .map(|r| r.url().clone());
                let first = self.exec_capped_full(rb, MAX_ALARM_PICTURE_BYTES).await?;
                self.follow_redirects(first, base).await?
            }
        };
        trace.observe(&fetched);
        let Fetched {
            status,
            body: bytes,
            ..
        } = fetched;

        // 1. Handle non-200 HTTP status FIRST: no decrypt attempt.
        trace.stage = "status";
        if status == StatusCode::UNAUTHORIZED {
            return Err(ApiError::SessionExpired);
        }
        if status != StatusCode::OK {
            // An EZVIZ error JSON maps through its code; anything else is a protocol error.
            let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
            return match (Reply { status, body }).code()? {
                200 => Err(ApiError::Protocol(
                    "alarm picture returned non-200 HTTP with code 200".into(),
                )),
                other => Err(map_code(other)),
            };
        }

        // 2. status == 200: check if it's already a valid image.
        if let Some(mime) = image_mime(&bytes) {
            return Ok(AlarmPicture { mime, bytes });
        }

        // 3. 200 but not an image: an EZVIZ error JSON with a non-200 code maps, no decrypt.
        trace.stage = "body";
        let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        if let Ok(code) = (Reply { status, body }).code()
            && code != 200
        {
            return Err(map_code(code));
        }

        // 4. Not an image and not an EZVIZ error JSON: with a key, try to decrypt.
        let Some(secret_value) = key else {
            // 5. No key and not a valid image: the encryption key is missing.
            return Err(ApiError::EncryptionKeyMissing);
        };
        trace.stage = "decrypt";
        match picture_crypto::decrypt_picture(&bytes, &secret_value.secret) {
            Ok(plain) => match image_mime(&plain) {
                Some(mime) => Ok(AlarmPicture { mime, bytes: plain }),
                None => Err(ApiError::EncryptionKeyWrong),
            },
            // Not the envelope format: nothing a code could open.
            Err(picture_crypto::CryptoError::NotEncrypted) => Err(ApiError::Protocol(
                "alarm picture is neither an image nor an encrypted picture".into(),
            )),
            Err(picture_crypto::CryptoError::Malformed) => Err(ApiError::Protocol(
                "alarm picture envelope is malformed".into(),
            )),
            Err(picture_crypto::CryptoError::WrongCode) => Err(ApiError::EncryptionKeyWrong),
        }
    }
}

impl CloudApi for HttpApi {
    fn login<'a>(&'a self, req: &'a LoginRequest) -> BoxFut<'a, Result<LoginOutcome, ApiError>> {
        Box::pin(self.login_impl(req))
    }

    fn send_mfa_code<'a>(&'a self, req: &'a LoginRequest) -> BoxFut<'a, Result<(), ApiError>> {
        Box::pin(self.send_mfa_code_impl(req))
    }

    fn captcha<'a>(&'a self, req: &'a LoginRequest) -> BoxFut<'a, Result<CaptchaImage, ApiError>> {
        Box::pin(self.captcha_impl(req))
    }

    fn refresh<'a>(&'a self, s: &'a Session) -> BoxFut<'a, Result<Session, ApiError>> {
        Box::pin(self.refresh_impl(s))
    }

    fn logout<'a>(&'a self, s: &'a Session) -> BoxFut<'a, Result<(), ApiError>> {
        Box::pin(self.logout_impl(s))
    }

    fn devices<'a>(&'a self, s: &'a Session) -> BoxFut<'a, Result<Vec<CloudDevice>, ApiError>> {
        Box::pin(self.devices_impl(s))
    }

    fn ptz<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        dir: PtzDirection,
        action: PtzAction,
        speed: u8,
    ) -> BoxFut<'a, Result<(), ApiError>> {
        Box::pin(self.ptz_impl(s, serial, dir, action, speed))
    }

    fn ptz_point<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        x: f64,
        y: f64,
    ) -> BoxFut<'a, Result<(), ApiError>> {
        Box::pin(self.ptz_point_impl(s, serial, x, y))
    }

    /// Read-only and always on (verified live, `docs/recon/ezviz-preset-names.md`).
    fn presets<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
    ) -> BoxFut<'a, Result<Vec<CloudPreset>, ApiError>> {
        Box::pin(self.presets_impl(s, serial))
    }

    /// Gated like [`CloudApi::presets`]: `api/device/preset/config` with `GOTO_PRESET`; the
    /// reply shape awaits live verification (`docs/recon/ezviz-live-quality-light-presets.md` §3).
    fn goto_preset<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        index: u32,
    ) -> BoxFut<'a, Result<(), ApiError>> {
        Box::pin(self.config_preset_impl(s, serial, index, presets::PresetOp::Goto))
    }

    /// Legacy `api/device/preset/*` response shapes await live verification
    /// (`docs/recon/ezviz-live-quality-light-presets.md` §3).
    fn set_preset<'a>(
        &'a self,
        _s: &'a Session,
        _serial: &'a str,
        _name: Option<&'a str>,
    ) -> BoxFut<'a, Result<u32, ApiError>> {
        Box::pin(async { Err(ApiError::NotSupported) })
    }

    /// Gated like [`CloudApi::presets`]: the legacy `api/device/preset/update` reply shape
    /// awaits live verification (`docs/recon/ezviz-live-quality-light-presets.md` §3).
    fn rename_preset<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        index: u32,
        name: &'a str,
    ) -> BoxFut<'a, Result<(), ApiError>> {
        Box::pin(self.rename_preset_impl(s, serial, index, name))
    }

    /// Gated like [`CloudApi::presets`]: `api/device/preset/config` with `CLE_PRESET`; the
    /// reply shape awaits live verification (`docs/recon/ezviz-live-quality-light-presets.md` §3).
    fn remove_preset<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        index: u32,
    ) -> BoxFut<'a, Result<(), ApiError>> {
        Box::pin(self.config_preset_impl(s, serial, index, presets::PresetOp::Clear))
    }

    fn alarms<'a>(
        &'a self,
        s: &'a Session,
        date: &'a str,
        end_time: Option<&'a str>,
    ) -> BoxFut<'a, Result<Vec<CloudAlarm>, ApiError>> {
        Box::pin(self.alarms_impl(s, date, end_time))
    }

    fn alarm_picture<'a>(
        &'a self,
        s: &'a Session,
        url: &'a str,
        key: Option<SecretValue>,
    ) -> BoxFut<'a, Result<AlarmPicture, ApiError>> {
        Box::pin(self.alarm_picture_impl(s, url, key))
    }

    fn switches<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
    ) -> BoxFut<'a, Result<Vec<CloudSwitch>, ApiError>> {
        Box::pin(self.switches_impl(s, serial))
    }

    fn set_switch<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        kind: u32,
        on: bool,
    ) -> BoxFut<'a, Result<(), ApiError>> {
        Box::pin(self.set_switch_impl(s, serial, kind, on))
    }

    fn siren<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        on: bool,
    ) -> BoxFut<'a, Result<(), ApiError>> {
        Box::pin(self.siren_impl(s, serial, on))
    }

    fn flip<'a>(&'a self, s: &'a Session, serial: &'a str) -> BoxFut<'a, Result<(), ApiError>> {
        Box::pin(self.flip_impl(s, serial))
    }

    fn sensitivity<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
    ) -> BoxFut<'a, Result<u8, ApiError>> {
        Box::pin(self.sensitivity_impl(s, serial))
    }

    fn set_sensitivity<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        level: u8,
    ) -> BoxFut<'a, Result<(), ApiError>> {
        Box::pin(self.set_sensitivity_impl(s, serial, level))
    }

    fn motion_area<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
    ) -> BoxFut<'a, Result<CloudArea, ApiError>> {
        Box::pin(self.motion_area_impl(s, serial))
    }

    fn set_motion_area<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        area: &'a str,
    ) -> BoxFut<'a, Result<(), ApiError>> {
        Box::pin(self.set_motion_area_impl(s, serial, area))
    }

    fn optionals<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
    ) -> BoxFut<'a, Result<CloudOptionals, ApiError>> {
        Box::pin(self.optionals_impl(s, serial))
    }

    fn set_key_value<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        key: &'a str,
        value: &'a str,
    ) -> BoxFut<'a, Result<(), ApiError>> {
        Box::pin(self.set_key_value_impl(s, serial, key, value))
    }

    fn set_smart_fill_light<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        enabled: bool,
    ) -> BoxFut<'a, Result<(), ApiError>> {
        Box::pin(self.set_smart_fill_light_impl(s, serial, enabled))
    }

    fn set_image_flip_iot<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        enabled: bool,
        target: Option<&'a IotFeatureTarget>,
    ) -> BoxFut<'a, Result<(), ApiError>> {
        Box::pin(self.set_image_flip_iot_impl(s, serial, enabled, target, None))
    }
    fn set_image_flip_iot_styled<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
        enabled: bool,
        target: Option<&'a IotFeatureTarget>,
        style: Option<&'a str>,
    ) -> BoxFut<'a, Result<(), ApiError>> {
        Box::pin(self.set_image_flip_iot_impl(s, serial, enabled, target, style))
    }
    fn switch_defence_mode<'a>(
        &'a self,
        s: &'a Session,
        group_id: i64,
        mode: u8,
    ) -> BoxFut<'a, Result<(), ApiError>> {
        Box::pin(self.switch_defence_mode_impl(s, group_id, mode))
    }
    fn defence_schedule<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
    ) -> BoxFut<'a, Result<Value, ApiError>> {
        Box::pin(self.defence_schedule_impl(s, serial))
    }
    fn reboot<'a>(&'a self, s: &'a Session, serial: &'a str) -> BoxFut<'a, Result<(), ApiError>> {
        Box::pin(self.reboot_impl(s, serial))
    }
    fn storage<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
    ) -> BoxFut<'a, Result<Vec<CloudStorage>, ApiError>> {
        Box::pin(self.storage_impl(s, serial))
    }
    fn cloud_videos<'a>(
        &'a self,
        s: &'a Session,
        serial: &'a str,
    ) -> BoxFut<'a, Result<Vec<CloudVideo>, ApiError>> {
        Box::pin(self.cloud_videos_impl(s, serial))
    }
}

struct Reply {
    status: StatusCode,
    body: Value,
}

impl Reply {
    fn code(&self) -> Result<i64, ApiError> {
        meta_code(&self.body).ok_or_else(|| {
            ApiError::Protocol(if self.body.is_null() {
                format!("HTTP {} without a JSON body", self.status.as_u16())
            } else {
                // Key names only, never values: enough to add the next shape.
                format!(
                    "response without a result code (keys: {})",
                    key_names(&self.body)
                )
            })
        })
    }
}

/// Warns why a cloud call failed: the HTTP status, the vendor result code, the cloud's
/// cleaned reason and the shape (key names and value types) of the reply, never a value.
fn log_refusal(what: &str, status: Option<StatusCode>, body: &Value, err: &ApiError) {
    // 2009 is a camera that is simply offline, which the callers map and the app shows.
    if matches!(err, ApiError::Vendor { code } if code == "2009") {
        return;
    }
    crate::log::log(
        "warn",
        "cloud call refused",
        serde_json::json!({
            "call": what,
            "httpStatus": status.map(|s| s.as_u16()),
            "code": meta_code(body),
            "message": cloud_message(body),
            "msgDetail": cloud_msg_detail(body),
            "shape": describe_shape(body),
            "error": err.to_string(),
        }),
    );
}

/// The protocol error for a reply whose result code is fine but whose body the parser could
/// not read, with a warn that shows its shape (see [`describe_shape`]).
fn unreadable(what: &'static str, reply: &Reply) -> ApiError {
    let shape = describe_shape(&reply.body);
    crate::log::log(
        "warn",
        "unreadable cloud response",
        serde_json::json!({
            "call": what,
            "httpStatus": reply.status.as_u16(),
            "code": meta_code(&reply.body),
            "shape": shape,
        }),
    );
    ApiError::Protocol(format!("unreadable {what} response (shape: {shape})"))
}

/// Maps a reqwest error without its Display text, which contains the URL.
fn transport_error(e: reqwest::Error) -> ApiError {
    if super::dns::is_refusal(&e) {
        // The picture resolver refused a non-public answer: same error as a refused URL.
        picture_url_unusable()
    } else if e.is_timeout() {
        ApiError::Timeout
    } else if e.is_connect() {
        ApiError::Offline("connection failed".into())
    } else if e.is_builder() {
        ApiError::Protocol("request could not be built".into())
    } else {
        ApiError::Offline("connection lost".into())
    }
}

/// Result codes shared by every call. 1400 is the login throttle; the others are
/// the verification-code throttles pyezvizapi lists.
fn map_code(code: i64) -> ApiError {
    match code {
        1400 | 1041 | 1043 | 1006 | 1026 => ApiError::RateLimited,
        other => ApiError::Vendor {
            code: other.to_string(),
        },
    }
}

/// A picture fetch: the status, the cleaned content type, the redirect target (kept for
/// [`HttpApi::follow_redirects`]), how many redirects were followed, and the body.
struct Fetched {
    status: StatusCode,
    content_type: Option<String>,
    location: Option<String>,
    hops: usize,
    body: Vec<u8>,
}

/// Redirects followed for one picture (the storage hosts answer with one or two).
const MAX_PICTURE_HOPS: usize = camdeck_bridge_sdk::http::MAX_PICTURE_HOPS;

/// The media type of a `Content-Type` header: lower case, without parameters, and only when
/// it is made of plain token characters (it is logged).
fn clean_mime(raw: &str) -> String {
    let mime = raw.split(';').next().unwrap_or_default().trim();
    let plain = mime
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '+' | '-'));
    if plain && !mime.is_empty() && mime.len() <= 64 {
        mime.to_ascii_lowercase()
    } else {
        "unusual".into()
    }
}

fn picture_url_unusable() -> ApiError {
    ApiError::Protocol("alarm picture URL is not usable".into())
}

/// False for a host name or address that is this machine or a private network.
fn public_host(url: &reqwest::Url) -> bool {
    url.host_str()
        .is_some_and(camdeck_bridge_sdk::http::public_host)
}

/// What is known about one `events.picture` call, kept so that a failure warns once with
/// everything useful and nothing secret: no URL, host, token, key or body value (only the
/// scheme kind, status, content type, length, body kind and JSON shape).
struct PictureTrace {
    /// Where the call stopped: url, fetch, status, body or decrypt.
    stage: &'static str,
    url_kind: &'static str,
    signed: bool,
    status: Option<u16>,
    content_type: Option<String>,
    hops: usize,
    len: Option<usize>,
    kind: Option<String>,
}

impl PictureTrace {
    fn new(url: &str) -> Self {
        let url = url.trim();
        let url_kind = if url.starts_with("//") {
            "protocol-relative"
        } else if url.starts_with("https://") {
            "https"
        } else if url.starts_with("http://") {
            "http"
        } else if url.contains("://") {
            "other scheme"
        } else {
            "relative path"
        };
        Self {
            stage: "url",
            url_kind,
            signed: url.contains('?'),
            status: None,
            content_type: None,
            hops: 0,
            len: None,
            kind: None,
        }
    }

    fn observe(&mut self, fetched: &Fetched) {
        self.status = Some(fetched.status.as_u16());
        self.content_type.clone_from(&fetched.content_type);
        self.hops = fetched.hops;
        self.len = Some(fetched.body.len());
        self.kind = Some(body_kind(&fetched.body));
    }

    fn warn(&self, err: &ApiError) {
        crate::log::log(
            "warn",
            "alarm picture failed",
            serde_json::json!({
                "stage": self.stage,
                "urlKind": self.url_kind,
                "signedUrl": self.signed,
                "httpStatus": self.status,
                "contentType": self.content_type,
                "redirects": self.hops,
                "bytes": self.len,
                "bodyKind": self.kind,
                "error": err.to_string(),
            }),
        );
    }
}

/// A one-line description of a picture body that never contains a value: the image or
/// envelope format, or the shape of a JSON reply.
fn body_kind(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return "empty".into();
    }
    if let Some(mime) = image_mime(bytes) {
        return mime.into();
    }
    if bytes.starts_with(b"mutichhikpic") {
        return "framed multi-image envelope".into();
    }
    if bytes.windows(16).any(|w| w == b"hikencodepicture") {
        return "encrypted picture envelope".into();
    }
    if let Ok(value) = serde_json::from_slice::<Value>(bytes) {
        return format!("json {}", describe_shape(&value));
    }
    let head = &bytes[..bytes.len().min(16)];
    let trimmed = head.trim_ascii_start();
    if trimmed.starts_with(b"<") {
        return "markup".into();
    }
    if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        return "webp".into();
    }
    if bytes.starts_with(b"GIF8") {
        return "gif".into();
    }
    "unknown binary".into()
}

fn image_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else {
        None
    }
}

fn md5_hex(input: &str) -> String {
    Md5::digest(input.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn non_empty(value: Option<String>) -> Option<String> {
    value.filter(|v| !v.is_empty())
}

/// Device serials go into a URL path, so only plain identifier characters pass.
fn valid_serial(serial: &str) -> bool {
    !serial.is_empty()
        && serial.len() <= 64
        && serial
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// The host a code-1100 login answer points to.
fn redirect_host(body: Value) -> Result<String, ApiError> {
    let payload = LoginPayload::deserialize(body)
        .map_err(|_| ApiError::Protocol("unreadable region redirect".into()))?;
    payload
        .login_area
        .and_then(|a| a.api_domain)
        .and_then(|d| region::validated_host(&d))
        .ok_or_else(|| ApiError::Protocol("region redirect without an EZVIZ host".into()))
}

fn session_from_login(body: Value, host: &str, feature_code: &str) -> Result<Session, ApiError> {
    let payload = LoginPayload::deserialize(body)
        .map_err(|_| ApiError::Protocol("unreadable login response".into()))?;
    let login = payload.login_session.unwrap_or_default();
    let (Some(session_id), Some(refresh_session_id)) = (
        non_empty(login.session_id),
        non_empty(login.refresh_session_id),
    ) else {
        return Err(ApiError::Protocol("login response without session".into()));
    };
    let api_domain = match payload.login_area.and_then(|a| a.api_domain) {
        Some(domain) => region::validated_host(&domain)
            .ok_or_else(|| ApiError::Protocol("login response names a non-EZVIZ host".into()))?,
        None => host.to_string(),
    };
    Ok(Session {
        session_id: SecretString::from(session_id),
        refresh_session_id: SecretString::from(refresh_session_id),
        api_domain,
        feature_code: feature_code.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn md5_hex_is_lowercase_and_matches_known_vector() {
        assert_eq!(md5_hex("password"), "5f4dcc3b5aa765d61d8327deb882cf99");
        assert_eq!(md5_hex(""), "d41d8cd98f00b204e9800998ecf8427e");
    }

    #[test]
    fn serial_must_be_a_plain_identifier() {
        assert!(valid_serial("F12345678"));
        assert!(valid_serial("AB-12_cd"));
        assert!(!valid_serial(""));
        assert!(!valid_serial("../etc"));
        assert!(!valid_serial("a/b"));
        assert!(!valid_serial("a?b=c"));
        assert!(!valid_serial(&"A".repeat(65)));
    }

    #[test]
    fn image_mime_accepts_png_and_jpeg_only() {
        assert_eq!(image_mime(b"\x89PNG\r\n\x1a\n...."), Some("image/png"));
        assert_eq!(image_mime(&[0xFF, 0xD8, 0xFF, 0xE0]), Some("image/jpeg"));
        assert_eq!(image_mime(b"GIF89a"), None);
        assert_eq!(image_mime(b"{\"meta\":{}}"), None);
        assert_eq!(image_mime(b""), None);
    }

    #[test]
    fn rate_limit_codes_map_and_others_become_vendor() {
        assert!(matches!(map_code(1400), ApiError::RateLimited));
        assert!(matches!(map_code(1043), ApiError::RateLimited));
        assert!(matches!(map_code(1015), ApiError::Vendor { code } if code == "1015"));
    }

    fn cloud() -> HttpApi {
        HttpApi::new().unwrap()
    }

    fn urls(api: &HttpApi, url: &str) -> Vec<String> {
        api.picture_urls(url)
            .unwrap()
            .unwrap()
            .iter()
            .map(ToString::to_string)
            .collect()
    }

    #[test]
    fn a_cloud_https_picture_url_is_used_as_is() {
        let list = urls(&cloud(), "https://pic.example.com/a/b.jpg?sig=x");
        assert_eq!(list, ["https://pic.example.com/a/b.jpg?sig=x"]);
    }

    #[test]
    fn a_cloud_http_picture_url_is_tried_as_https_first_then_as_http() {
        let list = urls(&cloud(), " http://pic.example.com:80/a.jpg?sig=x ");
        assert_eq!(
            list,
            [
                "https://pic.example.com/a.jpg?sig=x",
                "http://pic.example.com/a.jpg?sig=x"
            ]
        );
        let list = urls(&cloud(), "http://pic.example.com:8080/a.jpg");
        assert_eq!(list[0], "https://pic.example.com:8080/a.jpg");
    }

    #[test]
    fn a_protocol_relative_picture_url_is_https() {
        let list = urls(&cloud(), "//pic.example.com/a.jpg");
        assert_eq!(list, ["https://pic.example.com/a.jpg"]);
    }

    #[test]
    fn a_path_is_not_a_picture_url() {
        assert!(cloud().picture_urls("/v3/alarm/picture").unwrap().is_none());
    }

    #[test]
    fn picture_urls_refuse_other_schemes_and_private_hosts() {
        let api = cloud();
        for bad in [
            "file:///C:/Windows/win.ini",
            "ftp://pic.example.com/a.jpg",
            "https://localhost/a.jpg",
            "https://127.0.0.1/a.jpg",
            "http://192.168.1.5/a.jpg",
            "https://[::1]/a.jpg",
            "https://printer.local/a.jpg",
            "https://intranet/a.jpg",
            "https://169.254.169.254/latest",
            "https://100.64.0.1/a.jpg",
            "https://[::ffff:10.0.0.1]/a.jpg",
            "https://pic.example.com@127.0.0.1/a.jpg",
            "https://localhost.localdomain/a.jpg",
            "https://nas.lan/a.jpg",
            "https://nas.home.arpa/a.jpg",
            "https://[::127.0.0.1]/a.jpg",
            "https://[64:ff9b::7f00:1]/a.jpg",
            "https://[2002:c0a8:101::1]/a.jpg",
            "https://198.18.0.1/a.jpg",
        ] {
            assert!(
                matches!(api.picture_urls(bad), Err(ApiError::Protocol(_))),
                "{bad}"
            );
        }
    }

    #[test]
    fn public_hosts_are_accepted() {
        for good in [
            "https://pic.example.com/x",
            "https://8.8.8.8/x",
            "https://[2606:4700::1111]/x",
        ] {
            assert!(public_host(&reqwest::Url::parse(good).unwrap()), "{good}");
        }
    }

    #[test]
    fn a_content_type_is_cleaned_before_it_is_logged() {
        assert_eq!(clean_mime("Image/JPEG; charset=binary"), "image/jpeg");
        assert_eq!(
            clean_mime("application/octet-stream"),
            "application/octet-stream"
        );
        assert_eq!(clean_mime("text/html\r\nX-Secret: 1"), "unusual");
        assert_eq!(clean_mime(""), "unusual");
    }

    #[test]
    fn a_body_is_described_without_its_values() {
        assert_eq!(body_kind(b""), "empty");
        assert_eq!(body_kind(&[0xFF, 0xD8, 0xFF, 0xE0]), "image/jpeg");
        assert_eq!(
            body_kind(b"xx hikencodepicture yy"),
            "encrypted picture envelope"
        );
        assert_eq!(body_kind(b"mutichhikpic.."), "framed multi-image envelope");
        assert_eq!(body_kind(b"  <html>"), "markup");
        assert_eq!(body_kind(&[1, 2, 3]), "unknown binary");
        let kind = body_kind(br#"{"meta":{"code":404,"message":"SECRET-VALUE"}}"#);
        assert!(kind.starts_with("json "), "{kind}");
        assert!(!kind.contains("SECRET-VALUE"), "{kind}");
    }

    fn cloud_resolving_to(ip: &str) -> HttpApi {
        let ip: std::net::IpAddr = ip.parse().unwrap();
        let dns = PublicOnlyDns::with_lookup(move |_| async move { Ok(vec![ip]) });
        HttpApi::build_with_dns(Base::Cloud, REQUEST_TIMEOUT, dns).unwrap()
    }

    /// A refusal of the picture URL itself (not a transport error).
    fn is_unusable(e: &ApiError) -> bool {
        matches!(e, ApiError::Protocol(m) if m.starts_with("alarm picture "))
    }

    /// `fetch_picture_urls` does not check its first URL (`picture_urls` does), so a test can
    /// start at a plain `http` mock server and see what the Cloud rules do with its replies.
    #[tokio::test]
    async fn cloud_mode_refuses_a_redirect_to_a_private_or_local_host() {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let server = MockServer::start().await;
        for (i, target) in [
            "https://10.0.0.5/inner.jpg",
            "http://pic.example.com/a.jpg",
            "https://pic.example.com@127.0.0.1/a.jpg",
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
            let err = cloud().fetch_picture_urls(vec![start]).await.err().unwrap();
            assert!(is_unusable(&err), "{target}: {err}");
        }
        // Each start URL was fetched once and no redirect target was.
        assert_eq!(server.received_requests().await.unwrap().len(), 9);
    }

    #[tokio::test]
    async fn cloud_mode_never_connects_to_a_name_that_resolves_to_a_private_address() {
        // The listener is on loopback, and the name is told to resolve there: the fetch must
        // fail at the resolver, so the listener sees no connection.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let api = cloud_resolving_to("127.0.0.1");
        let url = reqwest::Url::parse(&format!("http://rebind.example.com:{port}/p.jpg")).unwrap();
        let err = api.fetch_picture_urls(vec![url]).await.err().unwrap();
        assert!(is_unusable(&err), "{err}");
        assert!(!err.to_string().contains("rebind.example.com"), "{err}");
        let accepted = tokio::time::timeout(Duration::from_millis(200), listener.accept()).await;
        assert!(accepted.is_err(), "the listener was reached");
    }

    #[tokio::test]
    async fn a_failed_lookup_is_an_error_without_the_host_name() {
        let dns =
            PublicOnlyDns::with_lookup(|_| async { Err(std::io::Error::other("no such host")) });
        let api = HttpApi::build_with_dns(Base::Cloud, REQUEST_TIMEOUT, dns).unwrap();
        let url = reqwest::Url::parse("http://pic.example.com:9/p.jpg").unwrap();
        let err = api.fetch_picture_urls(vec![url]).await.err().unwrap();
        assert!(!err.to_string().contains("pic.example.com"), "{err}");
    }
}
