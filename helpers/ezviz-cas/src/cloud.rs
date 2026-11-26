//! EZVIZ cloud REST client: app login (with SMS/email verification), VTM resource discovery,
//! relay (VTDU) token and the per-device media key.
//!
//! Wire format ported from pyEzvizApi by RenierM26 (Apache-2.0, commit
//! d6b15d0628954c1913f03a2b83f393394cb22a19): `pyezvizapi/client.py`, `cloud/login.py`,
//! `streaming/cloud/bootstrap.py`, `streaming/cloud/protocol.py`. Endpoints are listed in
//! docs/recon/ezviz-protocols.md §8.
//!
//! Secrets (password, verification code, session ids, relay tokens, media key, contact
//! addresses) live in [`Secret`] only. Errors carry stage, numeric code and a fixed reason,
//! never server text, which could echo account data.
//!
//! Only read-only calls are implemented. Logout, defence, P2P registration, capture, PTZ and
//! device settings are deliberately absent.

use std::fmt;

use md5::{Digest, Md5};
use serde_json::Value;

use crate::redact::Secret;

pub const DEFAULT_API_HOST: &str = "apiieu.ezvizlife.com";

/// One HTTPS exchange. Implemented over WinHTTP in `https.rs`; tests use a scripted fake.
pub trait Transport {
    fn call(
        &self,
        method: &str,
        host: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: &[u8],
    ) -> Result<(u32, Vec<u8>), String>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloudError {
    pub stage: &'static str,
    pub code: Option<i64>,
    pub reason: &'static str,
}

impl fmt::Display for CloudError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.code {
            Some(c) => write!(f, "{}: {} (code {c})", self.stage, self.reason),
            None => write!(f, "{}: {}", self.stage, self.reason),
        }
    }
}

fn err(stage: &'static str, code: Option<i64>, reason: &'static str) -> CloudError {
    CloudError {
        stage,
        code,
        reason,
    }
}

/// Fixed meaning of login result codes (pyEzvizApi `cloud/login.py`).
pub fn login_reason(code: i64) -> &'static str {
    match code {
        200 => "ok",
        1100 => "region redirect",
        6002 => "verification code required",
        1011 => "verification code incorrect",
        1012 => "verification code expired",
        1013 => "incorrect username",
        1014 => "incorrect password",
        1226 => "incorrect credentials",
        1015 | 1101 => "captcha required",
        1141 => "captcha incorrect",
        1069 => "terminal limit reached",
        1102 => "region selection required",
        1407 => "client clock incorrect",
        1402 => "public key refresh required",
        1041 | 1006 | 1026 => "verification rate limited",
        1043 => "verification attempts exceeded",
        1400 => "account locked",
        _ => "unexpected result",
    }
}

/// MD5 hex of a MAC-style string `xx:xx:xx:xx:xx:xx`, as the app's `featureCode`.
pub fn feature_code(mac: [u8; 6]) -> String {
    let s = mac
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<Vec<_>>()
        .join(":");
    md5_hex(s.as_bytes())
}

pub fn md5_hex(b: &[u8]) -> String {
    Md5::digest(b).iter().map(|x| format!("{x:02x}")).collect()
}

/// Logged-in session.
#[derive(Debug, Clone)]
pub struct Session {
    pub api_host: String,
    pub session_id: Secret,
    pub rf_session_id: Secret,
}

/// Where a verification code can be sent. The address itself is secret.
#[derive(Debug, Clone)]
pub struct Contact {
    /// 1 = SMS, 3 = email.
    pub channel: u8,
    pub address: Secret,
    /// True when the server returned contact metadata (selects the channel-aware endpoint).
    pub from_metadata: bool,
}

#[derive(Debug)]
pub enum LoginOutcome {
    Ok(Session),
    /// Code 6002. `contact` is `None` when the account must confirm in the EZVIZ app.
    NeedCode {
        contact: Option<Contact>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resource {
    pub serial: String,
    pub channel: u32,
    pub resource_id: String,
    pub stream_biz_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VtmServer {
    pub host: String,
    pub port: u16,
}

#[derive(Debug, Clone, Default)]
pub struct PageList {
    pub resources: Vec<Resource>,
    pub vtm: Vec<(String, VtmServer)>,
}

impl PageList {
    pub fn find(&self, serial: &str, channel: Option<u32>) -> Option<&Resource> {
        self.resources
            .iter()
            .find(|r| r.serial == serial && channel.is_none_or(|c| r.channel == c))
    }
    pub fn vtm_for(&self, resource_id: &str) -> Option<&VtmServer> {
        self.vtm
            .iter()
            .find(|(id, _)| id == resource_id)
            .map(|(_, v)| v)
    }
}

pub struct Cloud<'t, T: Transport> {
    t: &'t T,
    feature_code: String,
    pub api_host: String,
    session: Option<Secret>,
}

const UA: &str = "okhttp/3.12.1";
const FORM: &str = "application/x-www-form-urlencoded";

impl<'t, T: Transport> Cloud<'t, T> {
    pub fn new(t: &'t T, feature_code: String) -> Self {
        Self {
            t,
            feature_code,
            api_host: DEFAULT_API_HOST.into(),
            session: None,
        }
    }

    pub fn with_session(t: &'t T, feature_code: String, s: &Session) -> Self {
        Self {
            t,
            feature_code,
            api_host: s.api_host.clone(),
            session: Some(s.session_id.clone()),
        }
    }

    fn headers(&self) -> Vec<(&str, &str)> {
        vec![
            ("featureCode", self.feature_code.as_str()),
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
            (
                "sessionId",
                self.session.as_ref().map_or("", |s| s.expose()),
            ),
            ("User-Agent", UA),
        ]
    }

    fn json(
        &self,
        stage: &'static str,
        method: &str,
        host: &str,
        path: &str,
        form: Option<&str>,
    ) -> Result<Value, CloudError> {
        let mut h = self.headers();
        if form.is_some() {
            h.push(("Content-Type", FORM));
        }
        let (status, body) = self
            .t
            .call(method, host, path, &h, form.unwrap_or("").as_bytes())
            .map_err(|_| err(stage, None, "transport error"))?;
        if !(200..300).contains(&status) {
            return Err(err(stage, Some(status as i64), "http status"));
        }
        serde_json::from_slice(&body).map_err(|_| err(stage, None, "invalid json"))
    }

    /// v5 login. `code` is the verification code on the second attempt, with the contact the
    /// code was sent to (its channel selects `msgType`).
    pub fn login(
        &mut self,
        account: &str,
        password: &Secret,
        code: Option<(&Secret, u8)>,
    ) -> Result<LoginOutcome, CloudError> {
        let pw = Secret::new(md5_hex(password.expose().as_bytes()));
        for _ in 0..3 {
            let msg_type = code.map_or("0".to_string(), |(_, ch)| ch.to_string());
            let biz = if code.is_some() { "TERMINAL_BIND" } else { "" };
            let fc = self.feature_code.clone();
            let body = Secret::new(crate::urlenc::form(&[
                ("account", account),
                ("password", pw.expose()),
                ("featureCode", &fc),
                ("msgType", &msg_type),
                ("bizType", biz),
                ("cuName", "SGFzc2lv"),
                ("smsCode", code.map_or("", |(c, _)| c.expose())),
            ]));
            let host = self.api_host.clone();
            let v = self.json(
                "login",
                "POST",
                &host,
                "/v3/users/login/v5",
                Some(body.expose()),
            )?;
            match parse_login(&v)? {
                LoginStep::Redirect(h) => self.api_host = h,
                LoginStep::Done(s) => {
                    self.api_host = s.api_host.clone();
                    self.session = Some(s.session_id.clone());
                    return Ok(LoginOutcome::Ok(s));
                }
                LoginStep::NeedCode(c) => {
                    return Ok(LoginOutcome::NeedCode {
                        contact: c.or_else(|| email_fallback(account)),
                    });
                }
            }
        }
        Err(err("login", Some(1100), "too many region redirects"))
    }

    /// Asks the server to send a verification code to `contact`.
    pub fn send_code(&self, contact: &Contact) -> Result<(), CloudError> {
        let ch = contact.channel.to_string();
        let (path, body) = if contact.from_metadata || contact.channel != 3 {
            (
                "/v3/users/checkcode/mt/unlogin/v5",
                crate::urlenc::form(&[
                    ("from", contact.address.expose()),
                    ("bizType", "TERMINAL_BIND"),
                    ("msgType", &ch),
                    ("imageCode", ""),
                ]),
            )
        } else {
            (
                "/v3/sms/nologin/checkcode",
                crate::urlenc::form(&[
                    ("from", contact.address.expose()),
                    ("bizType", "TERMINAL_BIND"),
                ]),
            )
        };
        let body = Secret::new(body);
        let v = self.json(
            "send-code",
            "POST",
            &self.api_host,
            path,
            Some(body.expose()),
        )?;
        match meta_code(&v) {
            Some(200) => Ok(()),
            c => Err(err(
                "send-code",
                c,
                c.map_or("unexpected result", login_reason),
            )),
        }
    }

    pub fn page_list(&self) -> Result<PageList, CloudError> {
        let v = self.json(
            "pagelist",
            "GET",
            &self.api_host,
            "/v3/userdevices/v1/resources/pagelist?filter=VTM&limit=50&groupId=-1&offset=0",
            None,
        )?;
        parse_page_list(&v)
    }

    /// The camera's current VTM server (`GET /v3/streaming/vtm/{serial}/{channel}`), as the
    /// EZVIZ app and pyEzvizApi fetch it before every stream; the pagelist copy can be stale,
    /// and a stale VTM answers 5404. Channel 0 is asked for as 1, as the app does.
    pub fn vtm_info(&self, serial: &str, channel: u32) -> Result<VtmServer, CloudError> {
        let path = format!(
            "/v3/streaming/vtm/{}/{}",
            crate::urlenc::enc(serial),
            channel.max(1)
        );
        let v = self.json("vtminfo", "GET", &self.api_host, &path, None)?;
        parse_vtm_info(&v)
    }

    /// Relay tokens from `{region}auth.ezvizlife.com/vtdutoken2`.
    pub fn vtdu_tokens(&self) -> Result<Vec<Secret>, CloudError> {
        let ssid = self
            .session
            .as_ref()
            .ok_or(err("vtdutoken2", None, "not logged in"))?;
        let host = auth_host(&self.api_host).ok_or(err("vtdutoken2", None, "unknown auth host"))?;
        let sign = Secret::new(jwt_claim_s(ssid).ok_or(err(
            "vtdutoken2",
            None,
            "session has no sign claim",
        ))?);
        let path = Secret::new(format!(
            "/vtdutoken2?ssid={}&sign={}",
            crate::urlenc::enc(ssid.expose()),
            crate::urlenc::enc(sign.expose())
        ));
        let v = self.json("vtdutoken2", "GET", &host, path.expose(), None)?;
        parse_vtdu_tokens(&v)
    }

    /// Media key for `serial` (`/api/device/query/encryptkey`).
    pub fn encrypt_key(&self, serial: &str) -> Result<Secret, CloudError> {
        let ssid = self
            .session
            .as_ref()
            .ok_or(err("encryptkey", None, "not logged in"))?;
        let fc = self.feature_code.clone();
        let body = Secret::new(crate::urlenc::form(&[
            ("serial", serial),
            ("clientNo", "web_site"),
            ("clientType", "3"),
            ("netType", "WIFI"),
            ("featureCode", &fc),
            ("sessionId", ssid.expose()),
        ]));
        let v = self.json(
            "encryptkey",
            "POST",
            &self.api_host,
            "/api/device/query/encryptkey",
            Some(body.expose()),
        )?;
        parse_encrypt_key(&v)
    }

    /// One `GET /v3/streaming/v2/records` page (SD-card index). Times are
    /// `YYYY-MM-DDTHH:MM:SS`; see [`crate::records`] for the window splitting around it.
    pub fn search_records_v2(
        &self,
        serial: &str,
        channel: u32,
        start: &str,
        stop: &str,
        size: u32,
    ) -> Result<Value, CloudError> {
        let q = crate::urlenc::form(&[
            ("deviceSerial", serial),
            ("channelNo", &channel.to_string()),
            ("startTime", start),
            ("stopTime", stop),
            ("size", &size.to_string()),
            ("sortBy", "0"),
            ("requireLabel", "0"),
        ]);
        let v = self.json(
            "records",
            "GET",
            &self.api_host,
            &format!("/v3/streaming/v2/records?{q}"),
            None,
        )?;
        let ok = meta_code(&v) == Some(200)
            || v.get("resultCode")
                .and_then(|c| c.as_i64().or_else(|| c.as_str()?.parse().ok()))
                == Some(0);
        if !ok {
            return Err(err("records", meta_code(&v), "unexpected result"));
        }
        Ok(v)
    }
}

pub enum LoginStep {
    Done(Session),
    Redirect(String),
    NeedCode(Option<Contact>),
}

fn meta_code(v: &Value) -> Option<i64> {
    let c = v.get("meta")?.get("code")?;
    c.as_i64().or_else(|| c.as_str()?.parse().ok())
}

fn str_at<'a>(v: &'a Value, path: &[&str]) -> Option<&'a str> {
    let mut cur = v;
    for k in path {
        cur = cur.get(k)?;
    }
    cur.as_str()
}

/// Only accepts EZVIZ API hosts, so a tampered redirect cannot send credentials elsewhere.
pub fn valid_api_host(h: &str) -> bool {
    let h = h.trim().to_ascii_lowercase();
    (h.ends_with(".ezvizlife.com") || h.ends_with(".ezvizru.com"))
        && h.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
}

fn clean_host(h: &str) -> String {
    let h = h.trim();
    let h = h.strip_prefix("https://").unwrap_or(h);
    h.trim_end_matches('/').to_ascii_lowercase()
}

pub fn parse_login(v: &Value) -> Result<LoginStep, CloudError> {
    match meta_code(v) {
        Some(200) => {
            let sid = str_at(v, &["loginSession", "sessionId"]).ok_or(err(
                "login",
                Some(200),
                "missing session",
            ))?;
            let rf = str_at(v, &["loginSession", "rfSessionId"]).unwrap_or("");
            let host = str_at(v, &["loginArea", "apiDomain"])
                .map(clean_host)
                .unwrap_or_else(|| DEFAULT_API_HOST.into());
            if !valid_api_host(&host) {
                return Err(err("login", Some(200), "unexpected api host"));
            }
            Ok(LoginStep::Done(Session {
                api_host: host,
                session_id: Secret::new(sid),
                rf_session_id: Secret::new(rf),
            }))
        }
        Some(1100) => {
            let host = str_at(v, &["loginArea", "apiDomain"])
                .map(clean_host)
                .ok_or(err("login", Some(1100), "redirect without host"))?;
            if !valid_api_host(&host) {
                return Err(err("login", Some(1100), "unexpected api host"));
            }
            Ok(LoginStep::Redirect(host))
        }
        Some(6002) => Ok(LoginStep::NeedCode(mfa_contact(v))),
        Some(c) => Err(err("login", Some(c), login_reason(c))),
        None => Err(err("login", None, "missing result code")),
    }
}

/// Picks the email contact, else the phone, from `loginUser` / `contactExt`; masked values
/// (containing `*`) are unusable.
fn mfa_contact(v: &Value) -> Option<Contact> {
    let info = v.get("loginUser").or_else(|| v.get("contactExt"))?;
    for (ch, name) in [(3u8, "email"), (1u8, "phone")] {
        if let Some(s) = info.get(name).and_then(Value::as_str)
            && !s.trim().is_empty()
            && !s.contains('*')
        {
            return Some(Contact {
                channel: ch,
                address: Secret::new(s),
                from_metadata: true,
            });
        }
    }
    None
}

fn email_fallback(account: &str) -> Option<Contact> {
    account.contains('@').then(|| Contact {
        channel: 3,
        address: Secret::new(account),
        from_metadata: false,
    })
}

fn as_u32(v: &Value) -> Option<u32> {
    v.as_u64()
        .map(|x| x as u32)
        .or_else(|| v.as_str()?.trim().parse().ok())
}

pub fn parse_page_list(v: &Value) -> Result<PageList, CloudError> {
    if let Some(c) = meta_code(v)
        && c != 200
    {
        return Err(err("pagelist", Some(c), "unexpected result"));
    }
    let mut out = PageList::default();
    for r in v
        .get("resourceInfos")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let (Some(serial), Some(id)) = (
            r.get("deviceSerial").and_then(Value::as_str),
            r.get("resourceId").and_then(Value::as_str),
        ) else {
            continue;
        };
        out.resources.push(Resource {
            serial: serial.into(),
            channel: r.get("localIndex").and_then(as_u32).unwrap_or(1),
            resource_id: id.into(),
            stream_biz_url: r
                .get("streamBizUrl")
                .and_then(Value::as_str)
                .unwrap_or("")
                .into(),
        });
    }
    if let Some(m) = v.get("VTM").and_then(Value::as_object) {
        for (id, s) in m {
            if let Some(server) = parse_vtm_server(s) {
                out.vtm.push((id.clone(), server));
            }
        }
    }
    Ok(out)
}

/// One VTM server entry: host from `externalIp`, `domain` or `internalIp` (first non-empty),
/// and a valid `port`.
fn parse_vtm_server(s: &Value) -> Option<VtmServer> {
    let host = ["externalIp", "domain", "internalIp"]
        .iter()
        .filter_map(|k| s.get(*k).and_then(Value::as_str))
        .map(str::trim)
        .find(|h| !h.is_empty())?;
    let port = s
        .get("port")
        .and_then(as_u32)
        .filter(|p| (1..=65535).contains(p))?;
    Some(VtmServer {
        host: host.into(),
        port: port as u16,
    })
}

/// The `streamServerConfig` of a `/v3/streaming/vtm` reply.
pub fn parse_vtm_info(v: &Value) -> Result<VtmServer, CloudError> {
    if let Some(c) = meta_code(v)
        && c != 200
    {
        return Err(err("vtminfo", Some(c), "unexpected result"));
    }
    v.get("streamServerConfig")
        .and_then(parse_vtm_server)
        .ok_or(err("vtminfo", None, "no stream server"))
}

pub fn parse_vtdu_tokens(v: &Value) -> Result<Vec<Secret>, CloudError> {
    let rc = v
        .get("retcode")
        .and_then(|c| c.as_i64().or_else(|| c.as_str()?.parse().ok()));
    if rc != Some(0) {
        return Err(err("vtdutoken2", rc, "unexpected result"));
    }
    let toks: Vec<Secret> = v
        .get("tokens")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(Secret::new)
        .collect();
    if toks.is_empty() {
        return Err(err("vtdutoken2", Some(0), "no tokens"));
    }
    Ok(toks)
}

pub fn parse_encrypt_key(v: &Value) -> Result<Secret, CloudError> {
    let rc = v.get("resultCode").and_then(|c| {
        c.as_str()
            .and_then(|s| s.parse().ok())
            .or_else(|| c.as_i64())
    });
    match rc {
        Some(0) => v
            .get("encryptkey")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(Secret::new)
            .ok_or(err("encryptkey", Some(0), "missing key")),
        Some(20002) => Err(err("encryptkey", Some(20002), "verification required")),
        Some(2009) => Err(err("encryptkey", Some(2009), "device unreachable")),
        c => Err(err("encryptkey", c, "unexpected result")),
    }
}

/// `apii{region}.ezvizlife.com` → `{region}auth.ezvizlife.com`.
pub fn auth_host(api_host: &str) -> Option<String> {
    let region = api_host
        .strip_prefix("apii")?
        .strip_suffix(".ezvizlife.com")?;
    (!region.is_empty() && region.chars().all(|c| c.is_ascii_alphanumeric()))
        .then(|| format!("{region}auth.ezvizlife.com"))
}

/// Claim `s` of the session JWT payload (base64url, unverified).
pub fn jwt_claim_s(jwt: &Secret) -> Option<String> {
    let payload = jwt.expose().split('.').nth(1)?;
    let raw = b64url_decode(payload)?;
    let v: Value = serde_json::from_slice(&raw).ok()?;
    match v.get("s")? {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

pub fn b64url_decode(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in s.bytes() {
        let d = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            b'=' => break,
            _ => return None,
        };
        acc = (acc << 6) | d as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

/// `ysproto://host:port/live?...` for the VTM stream-info request. Parameters from
/// `streamBizUrl` come first; the fixed keys override them in place (Python dict order).
/// `stream` is the quality: 1 = main, 2 = sub.
pub fn live_url(
    server: &VtmServer,
    res: &Resource,
    token: &Secret,
    stream: u8,
    timestamp_ms: u64,
) -> Secret {
    ysproto(
        server,
        "live",
        &live_params(res, token, stream, timestamp_ms, 9),
    )
}

/// SD-card playback selector (pyEzvizApi `build_vtm_playback_url`): the live parameters with
/// `cln=3` and no `vip`, then `begin`/`end` (`YYYYMMDDTHHMMSSZ`, see [`vtm_time`]), `serial`,
/// `etp=1`, `rnd` and an optional cloud segment id `lid`.
pub fn playback_url(
    server: &VtmServer,
    res: &Resource,
    token: &Secret,
    begin: &str,
    end: &str,
    lid: Option<&str>,
    timestamp_ms: u64,
) -> Secret {
    let mut p = live_params(res, token, 1, timestamp_ms, 3);
    p.retain(|(k, _)| k != "vip");
    let rnd = (timestamp_ms & 0x7fff_ffff).to_string();
    let mut extra = vec![
        ("begin", begin),
        ("end", end),
        ("serial", res.serial.as_str()),
        ("etp", "1"),
        ("rnd", rnd.as_str()),
    ];
    if let Some(l) = lid {
        extra.push(("lid", l));
    }
    set_params(&mut p, extra.into_iter().map(|(k, v)| (k, v.to_string())));
    ysproto(server, "playback", &p)
}

fn live_params(
    res: &Resource,
    token: &Secret,
    stream: u8,
    timestamp_ms: u64,
    client_type: u32,
) -> Vec<(String, String)> {
    let mut params: Vec<(String, String)> = parse_query(&res.stream_biz_url);
    let fixed = [
        ("dev", res.serial.clone()),
        ("chn", res.channel.to_string()),
        ("stream", stream.to_string()),
        ("cln", client_type.to_string()),
        ("isp", "0".into()),
        ("auth", "1".into()),
        ("ssn", token.expose().to_string()),
        ("vip", "0".into()),
        ("timestamp", timestamp_ms.to_string()),
    ];
    set_params(&mut params, fixed);
    params
}

fn set_params<'a>(
    params: &mut Vec<(String, String)>,
    kv: impl IntoIterator<Item = (&'a str, String)>,
) {
    for (k, v) in kv {
        match params.iter_mut().find(|(pk, _)| pk == k) {
            Some(p) => p.1 = v,
            None => params.push((k.into(), v)),
        }
    }
}

fn ysproto(server: &VtmServer, path: &str, params: &[(String, String)]) -> Secret {
    let host = if server.host.contains(':') && !server.host.starts_with('[') {
        format!("[{}]", server.host)
    } else {
        server.host.clone()
    };
    let q = params
        .iter()
        .map(|(k, v)| format!("{}={}", quote_plus(k), quote_plus(v)))
        .collect::<Vec<_>>()
        .join("&");
    Secret::new(format!("ysproto://{host}:{}/{path}?{q}", server.port))
}

/// Unix seconds → `YYYYMMDDTHHMMSSZ` (UTC), the playback selector time format.
pub fn vtm_time(unix: i64) -> String {
    let (y, m, d, hh, mm, ss) = civil(unix);
    format!("{y:04}{m:02}{d:02}T{hh:02}{mm:02}{ss:02}Z")
}

/// Unix seconds → `(year, month, day, hour, minute, second)` in UTC (Howard Hinnant's
/// `civil_from_days`).
pub fn civil(unix: i64) -> (i64, u32, u32, u32, u32, u32) {
    let days = unix.div_euclid(86_400);
    let secs = unix.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (
        y,
        m,
        d,
        (secs / 3600) as u32,
        (secs % 3600 / 60) as u32,
        (secs % 60) as u32,
    )
}

/// `(year, month, day, h, m, s)` UTC → Unix seconds (`days_from_civil`).
pub fn unix_from_civil(y: i64, m: u32, d: u32, hh: u32, mm: u32, ss: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = m as i64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    days * 86_400 + (hh as i64) * 3600 + (mm as i64) * 60 + ss as i64
}

fn parse_query(u: &str) -> Vec<(String, String)> {
    let q = match u.split_once('?') {
        Some((_, q)) => q,
        None if u.contains("://") => "",
        None => u,
    };
    q.split('&')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            (unquote_plus(k), unquote_plus(v))
        })
        .collect()
}

fn quote_plus(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                o.push(b as char)
            }
            b' ' => o.push('+'),
            _ => o.push_str(&format!("%{b:02X}")),
        }
    }
    o
}

fn unquote_plus(s: &str) -> String {
    let b = s.as_bytes();
    let mut o = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => o.push(b' '),
            b'%' if i + 2 < b.len() => {
                match u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16)
                {
                    Ok(x) => {
                        o.push(x);
                        i += 2;
                    }
                    Err(_) => o.push(b'%'),
                }
            }
            c => o.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&o).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::cell::RefCell;

    struct Fake {
        replies: RefCell<Vec<(u32, String)>>,
        seen: RefCell<Vec<(String, String, String, String)>>,
    }

    impl Fake {
        fn new(r: &[(u32, Value)]) -> Self {
            Self {
                replies: RefCell::new(r.iter().rev().map(|(s, v)| (*s, v.to_string())).collect()),
                seen: RefCell::default(),
            }
        }
    }

    impl Transport for Fake {
        fn call(
            &self,
            m: &str,
            h: &str,
            p: &str,
            hd: &[(&str, &str)],
            b: &[u8],
        ) -> Result<(u32, Vec<u8>), String> {
            let hs = hd
                .iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect::<Vec<_>>()
                .join(";");
            self.seen.borrow_mut().push((
                format!("{m} {h}{p}"),
                hs,
                String::from_utf8_lossy(b).into(),
                String::new(),
            ));
            let (s, body) = self.replies.borrow_mut().pop().ok_or("no reply")?;
            Ok((s, body.into_bytes()))
        }
    }

    fn jwt(claims: Value) -> String {
        let enc = |b: &[u8]| {
            const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
            let mut o = String::new();
            for ch in b.chunks(3) {
                let n = ch
                    .iter()
                    .enumerate()
                    .fold(0u32, |a, (i, x)| a | (*x as u32) << (16 - 8 * i));
                for i in 0..=ch.len() {
                    o.push(A[(n >> (18 - 6 * i) & 63) as usize] as char);
                }
            }
            o
        };
        format!(
            "{}.{}.sig",
            enc(b"{\"alg\":\"HS256\"}"),
            enc(claims.to_string().as_bytes())
        )
    }

    #[test]
    fn feature_code_is_md5_of_mac_string() {
        assert_eq!(
            feature_code([0, 0x1a, 0x2b, 0x3c, 0x4d, 0x5e]),
            md5_hex(b"00:1a:2b:3c:4d:5e")
        );
        assert_eq!(md5_hex(b""), "d41d8cd98f00b204e9800998ecf8427e");
    }

    #[test]
    fn login_redirect_then_mfa_then_ok() {
        let sid = jwt(json!({"s": "SIGNVALUE", "aud": "x"}));
        let fake = Fake::new(&[
            (
                200,
                json!({"meta": {"code": 1100}, "loginArea": {"apiDomain": "apiius.ezvizlife.com"}}),
            ),
            (
                200,
                json!({"meta": {"code": 6002}, "loginUser": {"email": "owner@example.org", "phone": "+84***"}}),
            ),
            (200, json!({"meta": {"code": 6002}})),
            (200, json!({"meta": {"code": 200}})),
            (
                200,
                json!({"meta": {"code": 200}, "loginSession": {"sessionId": sid, "rfSessionId": "RF-SECRET"},
                         "loginArea": {"apiDomain": "https://apiius.ezvizlife.com/"}}),
            ),
        ]);
        let mut c = Cloud::new(&fake, "fc".into());
        let pw = Secret::new("PASSWORD-SECRET");
        let LoginOutcome::NeedCode {
            contact: Some(contact),
        } = c.login("owner@example.org", &pw, None).unwrap()
        else {
            panic!("expected code request")
        };
        assert_eq!((contact.channel, contact.from_metadata), (3, true));
        assert_eq!(c.api_host, "apiius.ezvizlife.com");
        // Second call: no metadata → falls back to the account e-mail.
        let LoginOutcome::NeedCode { contact: Some(c2) } =
            c.login("owner@example.org", &pw, None).unwrap()
        else {
            panic!()
        };
        assert!(!c2.from_metadata);
        c.send_code(&contact).unwrap();
        let code = Secret::new("123456");
        let LoginOutcome::Ok(s) = c
            .login("owner@example.org", &pw, Some((&code, contact.channel)))
            .unwrap()
        else {
            panic!()
        };
        assert_eq!(s.api_host, "apiius.ezvizlife.com");
        assert_eq!(jwt_claim_s(&s.session_id).as_deref(), Some("SIGNVALUE"));

        let seen = fake.seen.borrow();
        assert_eq!(seen[0].0, "POST apiieu.ezvizlife.com/v3/users/login/v5");
        assert_eq!(seen[1].0, "POST apiius.ezvizlife.com/v3/users/login/v5");
        assert!(
            seen[0]
                .2
                .contains(&format!("password={}", md5_hex(b"PASSWORD-SECRET")))
        );
        assert!(
            !seen[0].2.contains("PASSWORD-SECRET"),
            "plain password never sent"
        );
        assert!(
            seen[0]
                .2
                .contains("msgType=0&bizType=&cuName=SGFzc2lv&smsCode=")
        );
        assert_eq!(
            seen[3].0,
            "POST apiius.ezvizlife.com/v3/users/checkcode/mt/unlogin/v5"
        );
        assert!(seen[3].2.contains("bizType=TERMINAL_BIND&msgType=3"));
        assert!(
            seen[4]
                .2
                .contains("msgType=3&bizType=TERMINAL_BIND&cuName=SGFzc2lv&smsCode=123456")
        );
        assert!(
            seen[0].1.contains("clientType=3") && seen[0].1.contains("User-Agent=okhttp/3.12.1")
        );
        assert!(
            seen[0]
                .1
                .contains("Content-Type=application/x-www-form-urlencoded")
        );
        // Nothing secret in Debug output of the session or contact.
        let dbg = format!("{s:?} {contact:?}");
        assert!(!dbg.contains("RF-SECRET") && !dbg.contains("owner@") && !dbg.contains(&sid));
    }

    #[test]
    fn login_errors_are_fixed_text() {
        let fake = Fake::new(&[(
            200,
            json!({"meta": {"code": 1014, "message": "bad pw for owner@example.org"}}),
        )]);
        let e = Cloud::new(&fake, "fc".into())
            .login("a", &Secret::new("p"), None)
            .unwrap_err();
        assert_eq!(
            e,
            CloudError {
                stage: "login",
                code: Some(1014),
                reason: "incorrect password"
            }
        );
        assert!(!e.to_string().contains("owner@"));
    }

    #[test]
    fn redirect_to_foreign_host_rejected() {
        let v = json!({"meta": {"code": 1100}, "loginArea": {"apiDomain": "evil.example.com"}});
        assert!(matches!(
            parse_login(&v),
            Err(CloudError {
                reason: "unexpected api host",
                ..
            })
        ));
        assert!(valid_api_host("api.ezvizru.com"));
        assert!(!valid_api_host("ezvizlife.com.evil.net"));
    }

    #[test]
    fn page_list_and_live_url() {
        let v = json!({"meta": {"code": 200},
            "resourceInfos": [
                {"deviceSerial": "BC1234567", "localIndex": "1", "resourceId": "R1",
                 "streamBizUrl": "ysproto://x/live?biz=4&chn=9&pd=a b"},
                {"deviceSerial": "BC7654321", "localIndex": 1, "resourceId": "R2"}],
            "VTM": {"R1": {"externalIp": "", "domain": "vtm.example", "port": "8554"},
                    "R2": {"internalIp": "10.0.0.1", "port": 99999}}});
        let p = parse_page_list(&v).unwrap();
        assert_eq!(p.resources.len(), 2);
        let r = p.find("BC1234567", Some(1)).unwrap();
        assert!(p.find("BC1234567", Some(2)).is_none());
        let s = p.vtm_for("R1").unwrap();
        assert_eq!(
            s,
            &VtmServer {
                host: "vtm.example".into(),
                port: 8554
            }
        );
        assert!(p.vtm_for("R2").is_none(), "invalid port dropped");
        let url = live_url(s, r, &Secret::new("TOK EN"), 1, 1700000000000);
        assert_eq!(
            url.expose(),
            "ysproto://vtm.example:8554/live?biz=4&chn=1&pd=a+b&dev=BC1234567&stream=1&cln=9&isp=0&auth=1&ssn=TOK+EN&vip=0&timestamp=1700000000000"
        );
        assert_eq!(format!("{url:?}"), "<redacted>");
        let sub = live_url(s, r, &Secret::new("TOK EN"), 2, 1700000000000);
        assert_eq!(
            sub.expose(),
            "ysproto://vtm.example:8554/live?biz=4&chn=1&pd=a+b&dev=BC1234567&stream=2&cln=9&isp=0&auth=1&ssn=TOK+EN&vip=0&timestamp=1700000000000"
        );
        let pb = playback_url(
            s,
            r,
            &Secret::new("T"),
            &vtm_time(1_700_000_000),
            &vtm_time(1_700_000_060),
            Some("L1"),
            0x1_8000_0001,
        );
        assert_eq!(
            pb.expose(),
            "ysproto://vtm.example:8554/playback?biz=4&chn=1&pd=a+b&dev=BC1234567&stream=1&cln=3&isp=0&auth=1&ssn=T\
             &timestamp=6442450945&begin=20231114T221320Z&end=20231114T221420Z&serial=BC1234567&etp=1&rnd=1&lid=L1"
        );
    }

    #[test]
    fn civil_time_roundtrip() {
        assert_eq!(vtm_time(0), "19700101T000000Z");
        assert_eq!(civil(951_782_400), (2000, 2, 29, 0, 0, 0));
        assert_eq!(civil(-1), (1969, 12, 31, 23, 59, 59));
        for t in [0i64, 951_782_400, 1_700_000_000, 4_102_444_799, -86_401] {
            let (y, m, d, h, mi, s) = civil(t);
            assert_eq!(unix_from_civil(y, m, d, h, mi, s), t);
        }
    }

    #[test]
    fn vtdu_tokens_flow() {
        let sid = jwt(json!({"s": "abc/def"}));
        let fake = Fake::new(&[(200, json!({"retcode": "0", "tokens": ["T1", "T2"]}))]);
        let s = Session {
            api_host: "apiieu.ezvizlife.com".into(),
            session_id: Secret::new(sid),
            rf_session_id: Secret::default(),
        };
        let c = Cloud::with_session(&fake, "fc".into(), &s);
        let t = c.vtdu_tokens().unwrap();
        assert_eq!(t[0].expose(), "T1");
        let seen = fake.seen.borrow();
        assert!(
            seen[0]
                .0
                .starts_with("GET euauth.ezvizlife.com/vtdutoken2?ssid=")
        );
        assert!(seen[0].0.ends_with("&sign=abc%2Fdef"));
        assert!(parse_vtdu_tokens(&json!({"retcode": 5})).is_err());
        assert!(parse_vtdu_tokens(&json!({"retcode": 0, "tokens": []})).is_err());
    }

    #[test]
    fn vtm_info_reads_stream_server_config() {
        let fake = Fake::new(&[
            (
                200,
                json!({"meta": {"code": 200}, "streamServerConfig": {
                    "externalIp": " ", "domain": "vtm.example.test", "port": 8554}}),
            ),
            (200, json!({"meta": {"code": 2003}})),
            (
                200,
                json!({"meta": {"code": 200}, "streamServerConfig": {"domain": "x"}}),
            ),
            (400, json!({})),
        ]);
        let s = Session {
            api_host: "apiieu.ezvizlife.com".into(),
            session_id: Secret::new("SID"),
            rf_session_id: Secret::default(),
        };
        let c = Cloud::with_session(&fake, "fc".into(), &s);
        let v = c.vtm_info("BC1", 0).unwrap();
        assert_eq!((v.host.as_str(), v.port), ("vtm.example.test", 8554));
        assert_eq!(
            fake.seen.borrow()[0].0,
            "GET apiieu.ezvizlife.com/v3/streaming/vtm/BC1/1"
        );
        let e = c.vtm_info("BC1", 2).unwrap_err();
        assert_eq!((e.stage, e.code), ("vtminfo", Some(2003)));
        assert_eq!(c.vtm_info("BC1", 1).unwrap_err().reason, "no stream server");
        assert_eq!(c.vtm_info("BC1", 1).unwrap_err().code, Some(400));
        assert!(fake.seen.borrow()[1].0.ends_with("/v3/streaming/vtm/BC1/2"));
    }

    #[test]
    fn auth_host_derivation() {
        assert_eq!(
            auth_host("apiieu.ezvizlife.com").as_deref(),
            Some("euauth.ezvizlife.com")
        );
        assert_eq!(
            auth_host("apiisgp.ezvizlife.com").as_deref(),
            Some("sgpauth.ezvizlife.com")
        );
        assert_eq!(auth_host("api.ezvizru.com"), None);
    }

    #[test]
    fn encrypt_key_codes() {
        assert_eq!(
            parse_encrypt_key(&json!({"resultCode": "0", "encryptkey": "ABCDEF"}))
                .unwrap()
                .expose(),
            "ABCDEF"
        );
        assert_eq!(
            parse_encrypt_key(&json!({"resultCode": "20002"}))
                .unwrap_err()
                .code,
            Some(20002)
        );
        assert_eq!(
            parse_encrypt_key(&json!({"resultCode": "2009"}))
                .unwrap_err()
                .reason,
            "device unreachable"
        );
        let fake = Fake::new(&[(200, json!({"resultCode": "0", "encryptkey": "KEYKEY"}))]);
        let s = Session {
            api_host: "apiieu.ezvizlife.com".into(),
            session_id: Secret::new("SID-SECRET"),
            rf_session_id: Secret::default(),
        };
        let k = Cloud::with_session(&fake, "fc".into(), &s)
            .encrypt_key("BC1")
            .unwrap();
        assert_eq!(k.expose(), "KEYKEY");
        let seen = fake.seen.borrow();
        assert_eq!(
            seen[0].0,
            "POST apiieu.ezvizlife.com/api/device/query/encryptkey"
        );
        assert!(seen[0].2.starts_with("serial=BC1&clientNo=web_site&clientType=3&netType=WIFI&featureCode=fc&sessionId=SID-SECRET"));
    }

    #[test]
    fn b64url_and_query_helpers() {
        assert_eq!(b64url_decode("aGk_").unwrap(), b"hi?");
        assert_eq!(b64url_decode("aGk"), Some(b"hi".to_vec()));
        assert!(b64url_decode("a!b").is_none());
        assert_eq!(
            parse_query("a=1&b=%2F+x&c"),
            vec![
                ("a".into(), "1".into()),
                ("b".into(), "/ x".into()),
                ("c".into(), "".into())
            ]
        );
        assert_eq!(unquote_plus("%zz%4"), "%zz%4");
    }
}
