//! Serde shapes of the EZVIZ cloud JSON responses. Everything is optional and
//! tolerant: a missing or oddly typed field degrades to "unknown", never a panic.
//!
//! No type here derives `Debug`: login and refresh payloads carry session ids.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, Ordering};

use super::AreaEncoding;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use camdeck_bridge::proto::codes::AreaReadIssue;
use serde::Deserialize;
use serde::de::{DeserializeOwned, Deserializer};
use serde_json::Value;
use time::{OffsetDateTime, PrimitiveDateTime, UtcOffset};

/// Result code of a response: `meta.code`, or `resultCode` on the few calls that
/// use it (where `0` means success and is reported as 200), or a top-level numeric
/// `status` as on gateway error bodies (pyEzvizApi `response_code` reads it too).
pub(crate) fn meta_code(body: &Value) -> Option<i64> {
    if let Some(code) = body
        .get("meta")
        .and_then(|m| m.get("code"))
        .and_then(as_i64)
    {
        return Some(code);
    }
    if let Some(code) = body.get("resultCode").and_then(as_i64) {
        return Some(if code == 0 { 200 } else { code });
    }
    body.get("status").and_then(as_i64)
}

/// Longest cloud message [`cloud_message`] keeps, in characters.
const MAX_CLOUD_MESSAGE_CHARS: usize = 120;

/// The human-readable reason in an error body (`meta.message`, `resultDes`, or the
/// Spring-style `message`/`msg`/`error`), cleaned for a log line: printable ASCII only,
/// every word that could be an id (five or more characters with a digit, or any `@`)
/// shown as `#`, cut to [`MAX_CLOUD_MESSAGE_CHARS`].
pub(crate) fn cloud_message(body: &Value) -> Option<String> {
    let raw = body
        .get("meta")
        .and_then(|m| m.get("message"))
        .or_else(|| body.get("resultDes"))
        .or_else(|| body.get("message"))
        .or_else(|| body.get("msg"))
        .or_else(|| body.get("error"))
        .and_then(Value::as_str)?;
    clean_cloud_text(raw)
}

/// The extra reason some refusals carry in `meta.moreInfo.msgDetail` (for example which
/// parameter was wrong), cleaned exactly like [`cloud_message`]. Nothing else in
/// `moreInfo` is read.
pub(crate) fn cloud_msg_detail(body: &Value) -> Option<String> {
    let raw = body
        .pointer("/meta/moreInfo/msgDetail")
        .and_then(Value::as_str)?;
    clean_cloud_text(raw)
}

fn clean_cloud_text(raw: &str) -> Option<String> {
    let printable: String = raw
        .chars()
        .map(|c| if c.is_ascii_graphic() { c } else { ' ' })
        .collect();
    let cleaned: Vec<String> = printable
        .split_whitespace()
        .map(|w| {
            let id_like = w.contains('@')
                || (w.chars().count() >= 5 && w.chars().any(|c| c.is_ascii_digit()));
            if id_like {
                "#".to_string()
            } else {
                w.to_string()
            }
        })
        .collect();
    let text: String = cleaned
        .join(" ")
        .chars()
        .take(MAX_CLOUD_MESSAGE_CHARS)
        .collect();
    (!text.is_empty()).then_some(text)
}

/// Most key names [`key_names`] lists.
const MAX_KEY_NAMES: usize = 12;
/// Longest key name [`key_names`] lists, in characters.
const MAX_KEY_NAME_CHARS: usize = 24;

/// The top-level key names of a response for a log line, never a value: at most
/// [`MAX_KEY_NAMES`] names, each cut to [`MAX_KEY_NAME_CHARS`] characters of
/// `[A-Za-z0-9_]`. A key with digits and no lower-case letter (a serial or an id used
/// as a map key) shows as `#`. A body that is not an object shows its JSON type.
pub(crate) fn key_names(body: &Value) -> String {
    let map = match body {
        Value::Object(map) => map,
        Value::Array(_) => return "(array)".into(),
        Value::String(_) => return "(string)".into(),
        Value::Number(_) => return "(number)".into(),
        Value::Bool(_) => return "(bool)".into(),
        Value::Null => return "(null)".into(),
    };
    let mut names: Vec<String> = map
        .keys()
        .take(MAX_KEY_NAMES)
        .map(|k| safe_key(k))
        .collect();
    if map.len() > MAX_KEY_NAMES {
        names.push("...".into());
    }
    names.join(",")
}

/// A key name that is safe to log: `#` for an id-like key, else `[A-Za-z0-9_]` only, cut.
fn safe_key(k: &str) -> String {
    let id_like =
        k.chars().any(|c| c.is_ascii_digit()) && !k.chars().any(|c| c.is_ascii_lowercase());
    if id_like {
        return "#".to_string();
    }
    k.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
        .take(MAX_KEY_NAME_CHARS)
        .collect()
}

/// Deepest object level [`describe_shape`] lists.
const MAX_SHAPE_DEPTH: usize = 4;
/// Longest [`describe_shape`] text, in characters.
const MAX_SHAPE_CHARS: usize = 400;

/// The shape of a JSON value for a log line: key names (see [`key_names`]) with the JSON
/// type of each value, nested to [`MAX_SHAPE_DEPTH`] levels. Never a value: a string shows
/// as `string` (or `string(json)` when it holds an embedded JSON document), a list as
/// `list[len]<first item shape>`. Enough to teach the next parser the real reply.
pub(crate) fn describe_shape(body: &Value) -> String {
    let mut text = shape_of(body, 0);
    if text.chars().count() > MAX_SHAPE_CHARS {
        text = text.chars().take(MAX_SHAPE_CHARS).collect();
        text.push_str("...");
    }
    text
}

fn shape_of(v: &Value, depth: usize) -> String {
    match v {
        Value::Null => "null".into(),
        Value::Bool(_) => "bool".into(),
        Value::Number(n) => if n.is_f64() { "float" } else { "int" }.into(),
        Value::String(s) => {
            let t = s.trim_start();
            if t.starts_with('{') || t.starts_with('[') {
                "string(json)".into()
            } else {
                "string".into()
            }
        }
        Value::Array(items) => match items.first() {
            None => "list[0]".into(),
            Some(first) if depth < MAX_SHAPE_DEPTH => {
                format!("list[{}]<{}>", items.len(), shape_of(first, depth + 1))
            }
            Some(_) => format!("list[{}]", items.len()),
        },
        Value::Object(map) if depth >= MAX_SHAPE_DEPTH => format!("object[{}]", map.len()),
        Value::Object(map) => {
            let mut parts: Vec<String> = map
                .iter()
                .take(MAX_KEY_NAMES)
                .map(|(k, v)| format!("{}:{}", safe_key(k), shape_of(v, depth + 1)))
                .collect();
            if map.len() > MAX_KEY_NAMES {
                parts.push("...".into());
            }
            format!("{{{}}}", parts.join(","))
        }
    }
}

fn as_i64(v: &Value) -> Option<i64> {
    match v {
        Value::Number(n) => n.as_i64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

fn lenient_i64<'de, D: Deserializer<'de>>(d: D) -> Result<Option<i64>, D::Error> {
    Ok(Option::<Value>::deserialize(d)?.as_ref().and_then(as_i64))
}

fn lenient_bool<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    Ok(match Option::<Value>::deserialize(d)? {
        Some(Value::Bool(b)) => b,
        Some(other) => as_i64(&other).is_some_and(|n| n != 0),
        None => false,
    })
}

fn lenient_string<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Ok(match Option::<Value>::deserialize(d)? {
        Some(Value::String(s)) => Some(s),
        Some(Value::Number(n)) => Some(n.to_string()),
        _ => None,
    })
}

/// A list whose malformed items are skipped; anything but a list is empty.
fn lenient_vec<'de, D, T>(d: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    Ok(match Option::<Value>::deserialize(d)? {
        Some(Value::Array(items)) => items
            .into_iter()
            .filter_map(|v| serde_json::from_value(v).ok())
            .collect(),
        _ => Vec::new(),
    })
}

/// A map whose malformed entries are skipped; anything but an object is empty.
fn lenient_map<'de, D, T>(d: D) -> Result<HashMap<String, T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    Ok(match Option::<Value>::deserialize(d)? {
        Some(Value::Object(map)) => map
            .into_iter()
            .filter_map(|(k, v)| serde_json::from_value(v).ok().map(|t| (k, t)))
            .collect(),
        _ => HashMap::new(),
    })
}

/// `loginArea.apiDomain`, present on login success and on the 1100 redirect.
#[derive(Deserialize, Default)]
#[serde(default)]
pub(crate) struct LoginArea {
    #[serde(rename = "apiDomain", deserialize_with = "lenient_string")]
    pub api_domain: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub(crate) struct LoginSession {
    #[serde(rename = "sessionId", deserialize_with = "lenient_string")]
    pub session_id: Option<String>,
    #[serde(rename = "rfSessionId", deserialize_with = "lenient_string")]
    pub refresh_session_id: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub(crate) struct LoginPayload {
    #[serde(rename = "loginSession")]
    pub login_session: Option<LoginSession>,
    #[serde(rename = "loginArea")]
    pub login_area: Option<LoginArea>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub(crate) struct SessionInfo {
    #[serde(rename = "sessionId", deserialize_with = "lenient_string")]
    pub session_id: Option<String>,
    #[serde(rename = "refreshSessionId", deserialize_with = "lenient_string")]
    pub refresh_session_id: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub(crate) struct RefreshPayload {
    #[serde(rename = "sessionInfo")]
    pub session_info: Option<SessionInfo>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub(crate) struct PageMeta {
    #[serde(rename = "hasNext", deserialize_with = "lenient_bool")]
    pub has_next: bool,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub(crate) struct DeviceInfo {
    #[serde(rename = "deviceSerial", deserialize_with = "lenient_string")]
    pub serial: Option<String>,
    #[serde(deserialize_with = "lenient_string")]
    pub name: Option<String>,
    #[serde(deserialize_with = "lenient_string")]
    pub version: Option<String>,
    #[serde(deserialize_with = "lenient_i64")]
    pub status: Option<i64>,
    #[serde(rename = "deviceType", deserialize_with = "lenient_string")]
    pub device_type: Option<String>,
    #[serde(rename = "deviceSubCategory", deserialize_with = "lenient_string")]
    pub device_sub_category: Option<String>,
    /// A JSON object, or a string holding one.
    #[serde(rename = "supportExt")]
    pub support_ext: Option<Value>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub(crate) struct WifiEntry {
    #[serde(deserialize_with = "lenient_string")]
    pub address: Option<String>,
    /// Signal strength in percent.
    #[serde(deserialize_with = "lenient_i64")]
    pub signal: Option<i64>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub(crate) struct ConnectionEntry {
    #[serde(rename = "localIp", deserialize_with = "lenient_string")]
    pub local_ip: Option<String>,
}

/// One page of `/v3/userdevices/v1/resources/pagelist`.
#[derive(Deserialize, Default)]
#[serde(default)]
pub(crate) struct PagelistPayload {
    pub page: Option<PageMeta>,
    #[serde(rename = "deviceInfos", deserialize_with = "lenient_vec")]
    pub device_infos: Vec<DeviceInfo>,
    #[serde(rename = "WIFI", deserialize_with = "lenient_map")]
    pub wifi: HashMap<String, WifiEntry>,
    #[serde(rename = "CONNECTION", deserialize_with = "lenient_map")]
    pub connection: HashMap<String, ConnectionEntry>,
    /// Serial → switch rows, present when the `SWITCH` filter is asked for.
    #[serde(rename = "SWITCH", deserialize_with = "lenient_map")]
    pub switch: HashMap<String, SwitchList>,
    /// Serial → status object (including `optionals`), present when `STATUS` is asked for.
    #[serde(rename = "STATUS", deserialize_with = "lenient_map")]
    pub status: HashMap<String, Value>,
    /// Serial → IoT feature metadata, present when `FEATURE_INFO` is asked for.
    #[serde(rename = "FEATURE_INFO", deserialize_with = "lenient_map")]
    pub feature_info: HashMap<String, Value>,
    /// Serial -> cloud plan, present when `CLOUD` is asked for.
    #[serde(rename = "CLOUD", deserialize_with = "lenient_map")]
    pub cloud: HashMap<String, Value>,
}

/// An active cloud plan: `CLOUD[serial].status == 1` (EZVIZ open-platform convention:
/// -2 unsupported, -1 never opened, 0 not activated, 1 active, 2 expired; unconfirmed).
pub(crate) fn cloud_plan_active(entry: Option<&Value>) -> bool {
    entry.and_then(|v| v.get("status")).and_then(value_as_i64) == Some(1)
}

/// One row of the pagelist `SWITCH` section: `{type, enable, channelNo?}`.
#[derive(Deserialize, Default)]
#[serde(default)]
pub(crate) struct SwitchEntry {
    #[serde(rename = "type", deserialize_with = "lenient_i64")]
    pub kind: Option<i64>,
    #[serde(deserialize_with = "lenient_bool")]
    pub enable: bool,
    #[serde(rename = "channelNo", deserialize_with = "lenient_i64")]
    pub channel: Option<i64>,
}

/// The switch rows of one camera; malformed rows are skipped.
#[derive(Deserialize, Default)]
#[serde(transparent)]
pub(crate) struct SwitchList(#[serde(deserialize_with = "lenient_vec")] pub Vec<SwitchEntry>);

impl SwitchList {
    /// `(type, on)` per switch type. A channel-scoped row (channel 1) wins over a
    /// device-level row of the same type, as in pyezvizapi.
    pub(crate) fn states(&self) -> Vec<(u32, bool)> {
        let mut out: Vec<(u32, bool, bool)> = Vec::new();
        for row in &self.0 {
            let Some(kind) = row.kind.and_then(|k| u32::try_from(k).ok()) else {
                continue;
            };
            let scoped = row.channel.is_some_and(|c| c > 0);
            match out.iter_mut().find(|(k, _, _)| *k == kind) {
                Some(slot) if scoped || !slot.2 => *slot = (kind, row.enable, scoped),
                Some(_) => {}
                None => out.push((kind, row.enable, scoped)),
            }
        }
        out.into_iter().map(|(k, on, _)| (k, on)).collect()
    }
}

/// `supportExt` keys that mean "this camera has pan/tilt": SupportPtz (154),
/// SupportPtzTopBottom (30) and SupportPtzLeftRight (31) in pyezvizapi's table.
const PTZ_KEYS: [&str; 3] = ["154", "30", "31"];

pub(crate) fn supports_ptz(support_ext: Option<&Value>) -> bool {
    support_ext_has(support_ext, &PTZ_KEYS)
}

/// Whether any of `keys` has a positive value in `supportExt` (an object, or a
/// string holding one).
pub(crate) fn support_ext_has(support_ext: Option<&Value>, keys: &[&str]) -> bool {
    let parsed;
    let map = match support_ext {
        Some(Value::Object(map)) => map,
        Some(Value::String(s)) => match serde_json::from_str::<Value>(s) {
            Ok(Value::Object(map)) => {
                parsed = map;
                &parsed
            }
            _ => return false,
        },
        _ => return false,
    };
    keys.iter()
        .any(|key| map.get(*key).and_then(as_i64).is_some_and(|n| n > 0))
}

/// Decodes a JSON object that may arrive either inline or as a JSON-encoded string.
pub(crate) fn decode_json_object(v: &Value) -> Option<serde_json::Map<String, Value>> {
    match v {
        Value::Object(map) => Some(map.clone()),
        Value::String(s) => match serde_json::from_str::<Value>(s).ok()? {
            Value::Object(map) => Some(map),
            _ => None,
        },
        _ => None,
    }
}

/// Lenient boolean extraction from a JSON value (`bool`, `0`/`1`, `"true"`/`"false"`).
pub(crate) fn value_as_bool(v: &Value) -> Option<bool> {
    match v {
        Value::Bool(b) => Some(*b),
        Value::Number(n) => n.as_i64().map(|i| i != 0),
        Value::String(s) => match s.trim().to_ascii_lowercase().as_str() {
            "true" | "1" | "yes" | "on" => Some(true),
            "false" | "0" | "no" | "off" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

/// Lenient integer extraction from a JSON value.
pub(crate) fn value_as_i64(v: &Value) -> Option<i64> {
    as_i64(v)
}

/// Extracts `STATUS[serial].optionals` as a JSON map (handles string-encoded JSON).
pub(crate) fn status_optionals(status: Option<&Value>) -> Option<serde_json::Map<String, Value>> {
    let obj = status.and_then(decode_json_object)?;
    obj.get("optionals").and_then(decode_json_object)
}

/// Whether `s` is a safe plain URL path segment for an IoT resource id or local index.
pub(crate) fn valid_iot_segment(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn is_video_resource_key(key: &str) -> bool {
    key.starts_with("Video") && valid_iot_segment(key)
}

fn is_numeric_local_index(key: &str) -> bool {
    !key.is_empty() && key.len() <= 16 && key.bytes().all(|b| b.is_ascii_digit())
}

fn cmp_key(a: &str, b: &str) -> std::cmp::Ordering {
    match (a.parse::<u32>(), b.parse::<u32>()) {
        (Ok(na), Ok(nb)) => na.cmp(&nb).then_with(|| a.cmp(b)),
        (Ok(_), Err(_)) => std::cmp::Ordering::Less,
        (Err(_), Ok(_)) => std::cmp::Ordering::Greater,
        (Err(_), Err(_)) => a.cmp(b),
    }
}

/// Sanitized key/type shape of one camera's `FEATURE_INFO` entry, for diagnostics:
/// decodes a JSON-encoded string first so inner keys are visible, and runs [`describe_shape`]
/// so zero values and zero id-like keys (serials) ever reach the log.
pub(crate) fn feature_info_shape(feature_info: &Value) -> String {
    match decode_json_object(feature_info) {
        Some(map) => describe_shape(&Value::Object(map)),
        None => describe_shape(feature_info),
    }
}

/// Extracts all `Video*` objects under `FEATURE_INFO[serial]`, supporting both
/// `FEATURE_INFO[serial][resource]` (defaulting `local_index` to `"1"`) and
/// `FEATURE_INFO[serial][localIndex][resource]`, in deterministic key order.
pub(crate) fn feature_video_entries(
    feature_info: Option<&Value>,
) -> Vec<(String, String, serde_json::Map<String, Value>)> {
    let Some(root) = feature_info.and_then(decode_json_object) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut root_keys: Vec<&String> = root.keys().collect();
    root_keys.sort_by(|a, b| cmp_key(a, b));

    // Top-level `FEATURE_INFO[serial][resource]` (omits `localIndex`, default `"1"`).
    for key in &root_keys {
        if is_video_resource_key(key)
            && let Some(video) = root.get(*key).and_then(decode_json_object)
        {
            out.push(((*key).clone(), "1".to_string(), video));
        }
    }

    // Nested `FEATURE_INFO[serial][localIndex][resource]` (localIndex must be numeric).
    for local_index in &root_keys {
        if !is_numeric_local_index(local_index) {
            continue;
        }
        let Some(entry) = root.get(*local_index).and_then(decode_json_object) else {
            continue;
        };
        let mut inner_keys: Vec<&String> = entry.keys().collect();
        inner_keys.sort_by(|a, b| cmp_key(a, b));
        for resource in inner_keys {
            if is_video_resource_key(resource)
                && let Some(video) = entry.get(resource).and_then(decode_json_object)
            {
                out.push((resource.clone(), (*local_index).clone(), video));
            }
        }
    }
    out
}

/// Extracts the first `Video*` entry `(resource_id, local_index, map)` nested under
/// `FEATURE_INFO[serial]` (supporting both `[localIndex][resource]` and `[resource]`).
#[cfg(test)]
pub(crate) fn feature_video_entry(
    feature_info: Option<&Value>,
) -> Option<(String, String, serde_json::Map<String, Value>)> {
    feature_video_entries(feature_info).into_iter().next()
}

/// Highest nesting level the tolerant readers below look into.
const MAX_SEARCH_DEPTH: usize = 4;

/// Key names that can hold the sensitivity level, most likely first (matched without case).
const LEVEL_KEYS: [&str; 9] = [
    "value",
    "sensitivity",
    "sensibility",
    "sensitivityValue",
    "sensitivityLevel",
    "level",
    "gradation",
    "currentValue",
    "current",
];

/// A level `1..=6` from a scalar: a number, a numeric string or a whole float.
fn level_of(v: &Value) -> Option<u8> {
    let n = match v {
        Value::Number(n) => n.as_i64().or_else(|| {
            n.as_f64()
                .filter(|f| f.fract() == 0.0 && f.abs() < 1e6)
                .map(|f| f as i64)
        }),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }?;
    u8::try_from(n).ok().filter(|l| (1..=6).contains(l))
}

/// The container behind a value: an object or list, also when the cloud sent it as a
/// JSON-encoded string.
fn container(v: &Value) -> Option<Value> {
    match v {
        Value::Object(_) | Value::Array(_) => Some(v.clone()),
        Value::String(s) => {
            let t = s.trim_start();
            if t.starts_with('{') || t.starts_with('[') {
                serde_json::from_str::<Value>(s).ok()
            } else {
                None
            }
        }
        _ => None,
    }
}

fn find_level(v: &Value, depth: usize) -> Option<u8> {
    if depth > MAX_SEARCH_DEPTH {
        return None;
    }
    match v {
        Value::Object(map) => {
            for key in LEVEL_KEYS {
                let Some((_, inner)) = map.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)) else {
                    continue;
                };
                if let Some(level) = level_of(inner) {
                    return Some(level);
                }
                if let Some(c) = container(inner)
                    && let Some(level) = find_level(&c, depth + 1)
                {
                    return Some(level);
                }
            }
            // Any other wrapper (`data`, `result`, ...), but never the `meta` block.
            map.iter()
                .filter(|(k, _)| !k.eq_ignore_ascii_case("meta"))
                .filter(|(k, _)| !LEVEL_KEYS.iter().any(|l| k.eq_ignore_ascii_case(l)))
                .filter_map(|(_, inner)| container(inner))
                .find_map(|c| find_level(&c, depth + 1))
        }
        Value::Array(items) => {
            // A per-type list: the motion entry (type 0) wins over the rest.
            let is_motion = |item: &&Value| {
                ["type", "sensitivityType", "alarmType"]
                    .iter()
                    .filter_map(|k| item.get(*k))
                    .any(|t| as_i64(t) == Some(0))
            };
            items
                .iter()
                .filter(is_motion)
                .find_map(|i| find_level(i, depth + 1))
                .or_else(|| items.iter().find_map(|i| find_level(i, depth + 1)))
        }
        _ => None,
    }
}

/// Parses the sensitivity level (`1..=6`) from `GET /v3/devconfig/v1/sensitivity/{serial}/{chn}`.
/// The real reply shape is not documented anywhere (pyEzvizApi returns it raw), so this looks
/// for the level under a handful of likely key names, at any depth up to
/// [`MAX_SEARCH_DEPTH`], in an object, a per-type list or a JSON-encoded string.
pub(crate) fn parse_sensitivity(body: &Value) -> Option<u8> {
    find_level(body, 0)
}

/// Largest grid edge the legacy motion area call is trusted with (a row mask is a `u32`).
const MOTION_AREA_MAX: i64 = 32;

const WIDTH_KEYS: [&str; 5] = ["width", "columns", "cols", "column", "col"];
const HEIGHT_KEYS: [&str; 4] = ["height", "rows", "row", "lines"];
const AREA_KEYS: [&str; 4] = ["area", "areaData", "mask", "masks"];

fn key_ci<'a>(map: &'a serde_json::Map<String, Value>, names: &[&str]) -> Option<&'a Value> {
    names
        .iter()
        .find_map(|n| map.iter().find(|(k, _)| k.eq_ignore_ascii_case(n)))
        .map(|(_, v)| v)
}

/// The object that holds the grid: the body itself or a wrapper (`data`, `result`, ...).
fn area_holder(v: &Value, depth: usize) -> Option<serde_json::Map<String, Value>> {
    if depth > MAX_SEARCH_DEPTH {
        return None;
    }
    let Value::Object(map) = container(v)? else {
        return None;
    };
    if key_ci(&map, &AREA_KEYS).is_some()
        && key_ci(&map, &WIDTH_KEYS).is_some()
        && key_ci(&map, &HEIGHT_KEYS).is_some()
    {
        return Some(map);
    }
    map.iter()
        .filter(|(k, _)| !k.eq_ignore_ascii_case("meta"))
        .find_map(|(_, inner)| area_holder(inner, depth + 1))
}

/// The masks of `area`: a string of masks separated by commas, semicolons or whitespace, or
/// a list of numbers or numeric strings. A string wrapped in JSON quotes (encoded twice) is
/// unwrapped first; no real reply has shown that, but the logged shape cannot rule it out.
/// Characters that separate the row masks of a text `area`.
fn is_area_separator(c: char) -> bool {
    c == ',' || c == ';' || c.is_whitespace()
}

/// A logged grid edge: the number when it is plausible (`0..=64`), else `"large"`, so a
/// stray value in a width or height field never reaches the log.
fn logged_dim(v: Option<i64>) -> Value {
    match v {
        Some(n) if (0..=64).contains(&n) => Value::from(n),
        Some(_) => Value::from("large"),
        None => Value::Null,
    }
}

fn area_masks(v: &Value) -> Option<Vec<u64>> {
    match v {
        Value::String(s) => {
            let trimmed = s.trim();
            let inner = if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"')
            {
                serde_json::from_str::<String>(trimmed).ok()?
            } else {
                trimmed.to_string()
            };
            inner
                .split(is_area_separator)
                .filter(|p| !p.is_empty())
                .map(|p| p.parse::<u64>().ok())
                .collect()
        }
        Value::Array(items) => items
            .iter()
            .map(|i| match i {
                Value::Number(n) => n.as_u64(),
                Value::String(s) => s.trim().parse().ok(),
                _ => None,
            })
            .collect(),
        _ => None,
    }
}

/// The bytes of a base64 `area`: a string of at least four characters in the base64
/// alphabet, a multiple of four long, with at least one character that is not a digit (a
/// string of digits is a decimal mask list). Newer cameras send one 4-byte word per row this
/// way (a 22 x 18 grid is 72 bytes, 96 characters).
fn packed_bytes(v: &Value) -> Option<Vec<u8>> {
    let text = v.as_str()?.trim();
    // A reply that wraps the whole text in quotes (a JSON string inside the string).
    let text = text
        .strip_prefix('"')
        .and_then(|t| t.strip_suffix('"'))
        .map_or(text, str::trim);
    if text.len() < 4
        || text.len() % 4 != 0
        || text.chars().all(|c| c.is_ascii_digit())
        || !text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '='))
    {
        return None;
    }
    B64.decode(text).ok()
}

/// Reverses the order of the low `width` bits of `bits` (`1..=32`). A packed row word keeps
/// the left column in bit 0 and the internal row mask keeps it in bit `width - 1`, so this
/// converts either way.
fn reverse_low_bits(bits: u32, width: u8) -> u32 {
    bits.reverse_bits() >> (32 - u32::from(width))
}

/// Rows of a base64 `area`, in the layout of the vendor's desktop client: exactly one 4-byte
/// big-endian word per row, top row first, the left column in bit 0 (`docs/recon/detection-area.md`).
/// A length other than `height * 4` is `MaskCount` and a cell past the `width` columns is
/// `MaskTooWide`.
fn decode_packed(bytes: &[u8], width: u8, height: u8) -> Result<Vec<u32>, AreaReadIssue> {
    if bytes.len() != usize::from(height) * 4 {
        return Err(AreaReadIssue::MaskCount);
    }
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|w| {
            let word = u32::from_be_bytes(*w);
            (u64::from(word) >> width == 0).then(|| reverse_low_bits(word, width))
        })
        .collect::<Option<Vec<u32>>>()
        .ok_or(AreaReadIssue::MaskTooWide)
}

/// Parses the grid from `queryMotionDetectArea`: `width`, `height` and `area` (the row
/// masks), in the body or a wrapper such as `data`, with a few alternative key names. Strict
/// about the grid itself: `area` must be exactly `height` masks that fit in `width` bits,
/// written as decimal numbers or packed in base64, or the reply is refused, with the reason,
/// so that nothing is ever written from a misread area.
pub(crate) fn parse_motion_area(body: &Value) -> Result<super::CloudArea, AreaReadIssue> {
    let data = area_holder(body, 0).ok_or(AreaReadIssue::NoGrid)?;
    let size = |keys: &[&str]| {
        key_ci(&data, keys)
            .and_then(as_i64)
            .filter(|n| (1..=MOTION_AREA_MAX).contains(n))
            .and_then(|n| u8::try_from(n).ok())
            .ok_or(AreaReadIssue::GridSize)
    };
    let (width, height) = (size(&WIDTH_KEYS)?, size(&HEIGHT_KEYS)?);
    let area = key_ci(&data, &AREA_KEYS).ok_or(AreaReadIssue::NoGrid)?;
    let Some(masks) = area_masks(area) else {
        let bytes = packed_bytes(area).ok_or(AreaReadIssue::NotMasks)?;
        return Ok(super::CloudArea {
            width,
            height,
            rows: decode_packed(&bytes, width, height)?,
            encoding: AreaEncoding::Packed,
        });
    };
    if masks.len() != usize::from(height) {
        return Err(AreaReadIssue::MaskCount);
    }
    let limit = (1u64 << width) - 1;
    let rows = masks
        .into_iter()
        .map(|m| u32::try_from(m).ok().filter(|_| m <= limit))
        .collect::<Option<Vec<u32>>>()
        .ok_or(AreaReadIssue::MaskTooWide)?;
    Ok(super::CloudArea {
        width,
        height,
        rows,
        encoding: AreaEncoding::Decimal,
    })
}

/// What a `queryMotionDetectArea` reply holds, for the diagnostic log line: the grid size,
/// how many row masks `area` has, the bit length of the widest one and which characters the
/// area text uses. Counts and character classes only, never a mask value.
pub(crate) fn motion_area_stats(body: &Value) -> Value {
    let Some(data) = area_holder(body, 0) else {
        return serde_json::json!({ "grid": false });
    };
    let area = key_ci(&data, &AREA_KEYS);
    let text = area.and_then(Value::as_str).map(str::trim);
    let packed = area.and_then(packed_bytes);
    // Same separators as `area_masks`, so an area it can split is never logged as `other`.
    let chars = text.map(|t| {
        if t.chars().all(|c| c.is_ascii_digit() || c == ',') {
            "digits"
        } else if t
            .chars()
            .all(|c| c.is_ascii_digit() || c == '"' || is_area_separator(c))
        {
            "digitsAndSeparators"
        } else if packed.is_some() {
            "base64"
        } else if t
            .chars()
            .all(|c| c.is_ascii_hexdigit() || is_area_separator(c))
        {
            "hex"
        } else {
            "other"
        }
    });
    let masks = area.and_then(area_masks);
    let mut stats = serde_json::json!({
        "grid": true,
        "width": logged_dim(key_ci(&data, &WIDTH_KEYS).and_then(as_i64)),
        "height": logged_dim(key_ci(&data, &HEIGHT_KEYS).and_then(as_i64)),
        "areaType": area.map(json_type),
        "areaLen": text.map(str::len).or_else(|| area.and_then(Value::as_array).map(Vec::len)),
        "areaChars": chars,
        "masks": masks.as_ref().map(Vec::len),
        "maxMaskBits": masks
            .as_ref()
            .map(|m| m.iter().map(|v| 64 - v.leading_zeros()).max().unwrap_or(0)),
    });
    // A base64 area adds its byte count (a grid of `height` rows has `height * 4` bytes).
    if let Some(bytes) = packed {
        stats["packedBytes"] = Value::from(bytes.len());
    }
    stats
}

fn json_type(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "bool",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

/// The `area` form value for `configMotionDetectArea`, in the form the camera used when it
/// was read: decimal row masks joined by commas, or base64 of one 4-byte big-endian word per
/// row (the inverse of [`decode_packed`]).
pub(crate) fn motion_area_string(rows: &[u32], width: u8, encoding: AreaEncoding) -> String {
    match encoding {
        AreaEncoding::Decimal => rows
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(","),
        AreaEncoding::Packed => B64.encode(
            rows.iter()
                .flat_map(|r| reverse_low_bits(*r, width).to_be_bytes())
                .collect::<Vec<u8>>(),
        ),
    }
}

/// A usable camera address: parses as an IP and is not the unspecified `0.0.0.0`.
pub(crate) fn usable_ip(raw: Option<&str>) -> Option<String> {
    let ip: IpAddr = raw?.trim().parse().ok()?;
    (!ip.is_unspecified()).then(|| ip.to_string())
}

/// One item of `GET /v3/unifiedmsg/list` (`ezviz-alarms.md` §1.2). The exact field names
/// are **Reported-by-users**/inferred, not confirmed against a live account (recon §2); a
/// field this guess gets wrong degrades to `None` and the item is skipped by
/// [`UnifiedMsgPayload`], never a panic or a misclassified alarm.
#[derive(Deserialize, Default)]
#[serde(default)]
pub(crate) struct UnifiedMsgItem {
    /// Cursor for the next call (`end_time`/`cursor` query param).
    #[serde(rename = "msgId", deserialize_with = "lenient_string")]
    pub msg_id: Option<String>,
    #[serde(rename = "deviceSerial", deserialize_with = "lenient_string")]
    pub device_serial: Option<String>,
    #[serde(deserialize_with = "lenient_string")]
    pub time: Option<String>,
    /// The alarm's local wall clock, `yyyy-MM-dd HH:mm:ss` without a zone (pyEzvizApi
    /// `timeStr`).
    #[serde(rename = "timeStr", deserialize_with = "lenient_string")]
    pub time_str: Option<String>,
    /// Preferred vendor sub-type hint, when present.
    #[serde(rename = "subType", deserialize_with = "lenient_string")]
    pub sub_type: Option<String>,
    /// Fallback hint when `subType` is absent.
    #[serde(rename = "alertType", deserialize_with = "lenient_string")]
    pub alert_type: Option<String>,
    #[serde(rename = "picUrl", deserialize_with = "lenient_string")]
    pub pic_url: Option<String>,
    /// The picture pyEzvizApi reads first; then `ext.pics` and `defaultPic`.
    #[serde(deserialize_with = "lenient_string")]
    pub pic: Option<String>,
    #[serde(rename = "defaultPic", deserialize_with = "lenient_string")]
    pub default_pic: Option<String>,
    /// The vendor's title ("Human detected"); pyEzvizApi falls back to `detail` and
    /// `sampleName`.
    #[serde(deserialize_with = "lenient_string")]
    pub title: Option<String>,
    #[serde(deserialize_with = "lenient_string")]
    pub detail: Option<String>,
    #[serde(rename = "sampleName", deserialize_with = "lenient_string")]
    pub sample_name: Option<String>,
    /// Extra fields; `ext.alarmType` is the numeric alarm code (pyEzvizApi). Some builds
    /// send `ext` as a JSON string, which [`UnifiedMsgItem::alarm_type`] also reads.
    pub ext: serde_json::Value,
}

impl UnifiedMsgItem {
    /// `ext` as a value, whether it came as an object or a JSON-encoded string.
    fn ext(&self) -> Option<std::borrow::Cow<'_, Value>> {
        match &self.ext {
            Value::String(raw) => serde_json::from_str::<Value>(raw)
                .ok()
                .map(std::borrow::Cow::Owned),
            other => Some(std::borrow::Cow::Borrowed(other)),
        }
    }

    /// `ext.alarmType` as a string, whether `ext` is an object or a JSON-encoded string.
    pub fn alarm_type(&self) -> Option<String> {
        let ext = self.ext()?;
        match ext.get("alarmType")? {
            serde_json::Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
            serde_json::Value::Number(n) if n.as_i64() != Some(0) => Some(n.to_string()),
            _ => None,
        }
    }

    /// The alarm picture as pyEzvizApi picks it: `pic`, the first of `ext.pics`
    /// (`;`-separated), `defaultPic`, then the older `picUrl`.
    pub fn picture(&self) -> Option<String> {
        let from_ext = self.ext().and_then(|ext| {
            ext.get("pics")?
                .as_str()?
                .split(';')
                .map(str::trim)
                .find(|p| !p.is_empty())
                .map(str::to_string)
        });
        [
            self.pic.clone(),
            from_ext,
            self.default_pic.clone(),
            self.pic_url.clone(),
        ]
        .into_iter()
        .flatten()
        .find(|p| !p.trim().is_empty())
    }

    /// The alarm time as RFC 3339, true UTC (an RFC 3339 `time` is kept as sent). See
    /// [`UnifiedMsgItem::at_in`]; the zone is the PC's at the alarm's instant.
    pub fn at(&self) -> Option<String> {
        self.at_in(&pc_offset_at)
    }

    /// The alarm time as RFC 3339 UTC, read as pyEzvizApi's `normalize_alarm_time` does.
    /// The epoch is `time` (milliseconds, seconds when small, a number or numeric text),
    /// else a numeric `ext.alarmStartTime`. The wall-clock text is `timeStr`, else a text
    /// `ext.alarmStartTime`, else a zone-less `time`; it is local time in `zone`.
    /// - Epoch only: the epoch, as UTC.
    /// - Text only: the text in `zone` at that instant (DST and negative offsets included).
    /// - Both: the epoch, unless it disagrees with the text and its own UTC wall clock
    ///   equals the text (within two minutes). That is the legacy local-clock epoch, which
    ///   encodes local wall time as if it were UTC; then the text in `zone` wins.
    pub(crate) fn at_in(
        &self,
        zone: &dyn Fn(OffsetDateTime) -> Option<UtcOffset>,
    ) -> Option<String> {
        use time::format_description::well_known::Rfc3339;
        let raw = self.time.as_deref().map(str::trim).unwrap_or("");
        if OffsetDateTime::parse(raw, &Rfc3339).is_ok() {
            return Some(raw.to_string());
        }
        let ext = self.ext();
        let ext_start = ext.as_deref().and_then(|e| e.get("alarmStartTime"));
        let epoch = raw
            .parse::<i64>()
            .ok()
            .or_else(|| ext_start.and_then(as_i64))
            .and_then(epoch_to_utc);
        let wall = [
            self.time_str.as_deref(),
            ext_start.and_then(Value::as_str),
            Some(raw),
        ]
        .into_iter()
        .flatten()
        .find_map(parse_wall_clock);
        let utc = match (epoch, wall) {
            (Some(e), Some(w)) => resolve_alarm_time(e, w, zone),
            (Some(e), None) => e,
            (None, Some(w)) => local_to_utc(w, zone),
            (None, None) => return None,
        };
        utc.format(&Rfc3339).ok()
    }

    /// The first non-empty of `title`, `detail` and `sampleName`.
    pub fn display_title(&self) -> Option<String> {
        [&self.title, &self.detail, &self.sample_name]
            .into_iter()
            .flatten()
            .find(|t| !t.trim().is_empty())
            .cloned()
    }
}

/// Epoch seconds or milliseconds (above 1e11, as pyEzvizApi decides) as a UTC time.
fn epoch_to_utc(epoch: i64) -> Option<OffsetDateTime> {
    let secs = if epoch > 100_000_000_000 {
        epoch / 1000
    } else {
        epoch
    };
    if secs <= 0 {
        return None;
    }
    OffsetDateTime::from_unix_timestamp(secs).ok()
}

/// `yyyy-MM-dd HH:mm:ss` without a zone.
fn parse_wall_clock(text: &str) -> Option<PrimitiveDateTime> {
    let fmt = time::macros::format_description!("[year]-[month]-[day] [hour]:[minute]:[second]");
    PrimitiveDateTime::parse(text.trim(), &fmt).ok()
}

/// The PC's UTC offset at `t`, as the OS rule gives it (DST included); `None` when the OS
/// cannot say, and the caller then reads local text as UTC (see [`zone_or_utc`]).
fn pc_offset_at(t: OffsetDateTime) -> Option<UtcOffset> {
    UtcOffset::local_offset_at(t).ok()
}

/// Set once the first failed zone lookup has been logged, so the warn shows once per process.
static ZONE_WARNED: AtomicBool = AtomicBool::new(false);

/// The looked-up offset, or UTC with a warn when the PC zone is unknown: local text read as
/// UTC is off by the real offset, so the log has to say why event times may be wrong.
fn zone_or_utc(offset: Option<UtcOffset>, warned: &AtomicBool) -> UtcOffset {
    offset.unwrap_or_else(|| {
        note_unknown_zone(warned);
        UtcOffset::UTC
    })
}

/// Logs the unknown-zone warn the first time for `warned`; `true` when it logged.
fn note_unknown_zone(warned: &AtomicBool) -> bool {
    if warned.swap(true, Ordering::Relaxed) {
        return false;
    }
    crate::log::log(
        "warn",
        "PC time zone unknown; EZVIZ event times are read as UTC and may be off",
        serde_json::json!({}),
    );
    true
}

/// A local wall time in `zone` as UTC. The offset is looked up at the instant it names,
/// so a DST change between now and then is honoured.
fn local_to_utc(
    wall: PrimitiveDateTime,
    zone: &dyn Fn(OffsetDateTime) -> Option<UtcOffset>,
) -> OffsetDateTime {
    let first = zone_or_utc(zone(wall.assume_utc()), &ZONE_WARNED);
    let guess = wall.assume_offset(first);
    let offset = zone(guess).unwrap_or(first);
    wall.assume_offset(offset).to_offset(UtcOffset::UTC)
}

/// How far an epoch and a wall-clock text may differ and still count as the same time.
const AGREE_SECS: i64 = 120;

/// Picks between an epoch and the wall-clock text sent with it (see
/// [`UnifiedMsgItem::at_in`]).
///
/// Assumption: the text is the camera's local wall clock. An epoch whose UTC wall clock
/// equals the text is therefore the legacy local-clock epoch and is moved to true UTC. A
/// genuine UTC epoch sent with text that is also UTC looks the same and is shifted by the
/// PC offset too; the two cannot be told apart from the payload.
fn resolve_alarm_time(
    epoch: OffsetDateTime,
    wall: PrimitiveDateTime,
    zone: &dyn Fn(OffsetDateTime) -> Option<UtcOffset>,
) -> OffsetDateTime {
    let local = local_to_utc(wall, zone);
    if (epoch - local).whole_seconds().abs() <= AGREE_SECS {
        return epoch;
    }
    let epoch_wall = PrimitiveDateTime::new(epoch.date(), epoch.time());
    if (epoch_wall - wall).whole_seconds().abs() <= AGREE_SECS {
        return local_to_utc(epoch_wall, zone);
    }
    epoch
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub(crate) struct UnifiedMsgData {
    #[serde(deserialize_with = "lenient_vec")]
    pub list: Vec<UnifiedMsgItem>,
}

/// One page of `GET /v3/unifiedmsg/list`. The list sits in a top-level `message` (the
/// shape pyEzvizApi reads first), else `messages`, else the older `data.list`.
#[derive(Deserialize, Default)]
#[serde(default)]
pub(crate) struct UnifiedMsgPayload {
    message: Value,
    messages: Value,
    data: Option<UnifiedMsgData>,
}

impl UnifiedMsgPayload {
    /// The items of the first list found; items of the wrong shape are skipped.
    pub fn into_items(self) -> Vec<UnifiedMsgItem> {
        for list in [self.message, self.messages] {
            if let Value::Array(items) = list {
                return items
                    .into_iter()
                    .filter_map(|v| serde_json::from_value(v).ok())
                    .collect();
            }
        }
        self.data.map(|d| d.list).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn unified_msg_item_reads_alarm_type_from_object_or_string_ext() {
        let obj: UnifiedMsgItem = serde_json::from_value(json!({
            "ext": {"alarmType": 10002}, "title": "", "detail": "Motion detected"
        }))
        .unwrap();
        assert_eq!(obj.alarm_type().as_deref(), Some("10002"));
        assert_eq!(obj.display_title().as_deref(), Some("Motion detected"));
        let text: UnifiedMsgItem =
            serde_json::from_value(json!({"ext": "{\"alarmType\":\"10015\"}"})).unwrap();
        assert_eq!(text.alarm_type().as_deref(), Some("10015"));
        let zero: UnifiedMsgItem =
            serde_json::from_value(json!({"ext": {"alarmType": 0}, "subType": "2701"})).unwrap();
        assert_eq!(zero.alarm_type(), None);
        let none: UnifiedMsgItem = serde_json::from_value(json!({"ext": [1, 2]})).unwrap();
        assert_eq!(none.alarm_type(), None);
        assert_eq!(none.display_title(), None);
    }

    #[test]
    fn meta_code_reads_meta_or_result_code() {
        assert_eq!(meta_code(&json!({"meta": {"code": 200}})), Some(200));
        assert_eq!(meta_code(&json!({"meta": {"code": "1100"}})), Some(1100));
        assert_eq!(meta_code(&json!({"resultCode": "0"})), Some(200));
        assert_eq!(meta_code(&json!({"resultCode": "-1"})), Some(-1));
        assert_eq!(
            meta_code(&json!({"status": 400, "error": "Bad"})),
            Some(400)
        );
        assert_eq!(meta_code(&json!({"status": "ok"})), None);
        assert_eq!(meta_code(&json!({"x": 1})), None);
    }

    #[test]
    fn cloud_message_keeps_the_reason_and_hides_ids() {
        let spring = json!({"status": 400, "error": "Bad Request",
            "message": "Required String parameter 'date' is not present"});
        assert_eq!(
            cloud_message(&spring).as_deref(),
            Some("Required String parameter 'date' is not present")
        );
        let meta =
            json!({"meta": {"code": 2003, "message": "device FAKE00012345 of a@b.c offline"}});
        assert_eq!(
            cloud_message(&meta).as_deref(),
            Some("device # of # offline")
        );
        assert!(cloud_message(&json!({"meta": {"code": 1}})).is_none());
        let long = json!({"msg": "word ".repeat(100)});
        assert!(cloud_message(&long).unwrap().len() <= MAX_CLOUD_MESSAGE_CHARS);
        assert_eq!(
            cloud_message(&json!({"msg": "a\nb\u{7}c"})).as_deref(),
            Some("a b c")
        );
    }

    #[test]
    fn cloud_msg_detail_reads_more_info_and_hides_ids() {
        let body = json!({"meta": {"code": 400, "message": "Incorrect request parameter.",
            "moreInfo": {"msgDetail": "field imageFlipStyle of FAKE00012345 a@b.c invalid"}}});
        assert_eq!(
            cloud_msg_detail(&body).as_deref(),
            Some("field imageFlipStyle of # # invalid")
        );
        assert!(cloud_msg_detail(&json!({"meta": {"code": 400}})).is_none());
        assert!(cloud_msg_detail(&json!({"meta": {"moreInfo": {"msgDetail": 5}}})).is_none());
        assert!(cloud_msg_detail(&json!({"meta": {"moreInfo": {"msgDetail": " "}}})).is_none());
    }

    #[test]
    fn key_names_show_names_never_values() {
        let body =
            json!({"meta": {"code": 1}, "page": {}, "FAKE00012345": 1, "a-b": "secret-value"});
        let names = key_names(&body);
        assert!(!names.contains("secret"), "{names}");
        assert!(!names.contains("FAKE"), "{names}");
        for k in ["meta", "page", "#", "ab"] {
            assert!(names.split(',').any(|n| n == k), "{names}");
        }
        assert_eq!(key_names(&json!([1, 2])), "(array)");
        assert_eq!(key_names(&Value::Null), "(null)");
        let many: serde_json::Map<String, Value> =
            (0..20).map(|i| (format!("k{i}x"), json!(i))).collect();
        assert!(key_names(&Value::Object(many)).ends_with(",..."));
        let long = json!({"x".repeat(50): 1});
        assert_eq!(key_names(&long).len(), MAX_KEY_NAME_CHARS);
    }

    #[test]
    fn describe_shape_shows_types_never_values() {
        let body = json!({
            "meta": {"code": 200, "message": "SENTINEL-MSG"},
            "data": {"sensitivity": [{"value": "SENTINEL-VAL", "type": 0}], "extra": "{\"a\":1}"},
            "FAKE00012345": 1.5,
            "flag": true,
            "none": null,
            "empty": [],
        });
        let shape = describe_shape(&body);
        assert!(
            !shape.contains("SENTINEL") && !shape.contains("FAKE"),
            "{shape}"
        );
        for part in [
            "meta:{code:int,message:string}",
            "data:{extra:string(json),sensitivity:list[1]<{type:int,value:string}>}",
            "#:float",
            "flag:bool",
            "none:null",
            "empty:list[0]",
        ] {
            assert!(shape.contains(part), "{part} in {shape}");
        }
        // Nesting and length are capped.
        let deep = json!({"a": {"b": {"c": {"d": {"e": 1}}}}});
        assert_eq!(describe_shape(&deep), "{a:{b:{c:{d:object[1]}}}}");
        let wide: serde_json::Map<String, Value> =
            (0..40).map(|i| (format!("key_{i}x"), json!("v"))).collect();
        let list = Value::Array(vec![Value::Object(wide.clone()), Value::Object(wide)]);
        assert!(describe_shape(&list).chars().count() <= MAX_SHAPE_CHARS + 3);
        assert_eq!(describe_shape(&json!("SENTINEL")), "string");
    }

    #[test]
    fn sensitivity_is_found_in_every_plausible_shape() {
        for (name, body, want) in [
            ("flat value", json!({"meta": {"code": 200}, "value": 4}), 4),
            ("flat sensitivity", json!({"sensitivity": 2}), 2),
            ("string number", json!({"data": {"value": "5"}}), 5),
            ("whole float", json!({"value": 3.0}), 3),
            (
                "list of objects",
                json!({"sensitivityList": [{"type": 0, "value": 6}]}),
                6,
            ),
            (
                "motion entry wins",
                json!({"data": [{"type": 1, "value": 2}, {"type": 0, "value": 5}]}),
                5,
            ),
            (
                "nested object",
                json!({"data": {"sensitivity": {"value": 3, "max": 6}}}),
                3,
            ),
            ("another name", json!({"result": {"sensibility": 1}}), 1),
            ("level key", json!({"data": {"level": 4}}), 4),
            ("camel case", json!({"data": {"sensitivityLevel": "2"}}), 2),
            ("json string", json!({"data": "{\"value\": 3}"}), 3),
            ("top-level list", json!([{"channel": 1, "value": 2}]), 2),
            (
                "deeply wrapped",
                json!({"meta": {"code": 200}, "resultData": {"cfg": {"items": [{"value": 6}]}}}),
                6,
            ),
        ] {
            assert_eq!(parse_sensitivity(&body), Some(want), "{name}");
        }
        for (name, body) in [
            ("meta code is not a level", json!({"meta": {"code": 200}})),
            ("out of range", json!({"value": 9})),
            ("zero", json!({"value": 0})),
            ("negative", json!({"value": -3})),
            ("not a number", json!({"value": "high"})),
            ("empty", json!({})),
            ("null", Value::Null),
            (
                "unrelated numbers",
                json!({"channel": 1, "type": 0, "count": 2}),
            ),
        ] {
            assert_eq!(parse_sensitivity(&body), None, "{name}");
        }
    }

    #[test]
    fn unified_msg_time_and_picture_follow_pyezvizapi() {
        let item: UnifiedMsgItem = serde_json::from_value(json!({
            "time": 1_735_725_600_000_i64,
            "ext": {"pics": ";https://example.invalid/a.jpg;https://example.invalid/b.jpg"},
            "defaultPic": "https://example.invalid/d.jpg"
        }))
        .unwrap();
        assert_eq!(item.at().as_deref(), Some("2025-01-01T10:00:00Z"));
        assert_eq!(
            item.picture().as_deref(),
            Some("https://example.invalid/a.jpg")
        );
        let item: UnifiedMsgItem = serde_json::from_value(json!({
            "time": "1735725600", "pic": "https://example.invalid/p.jpg", "picUrl": "x"
        }))
        .unwrap();
        assert_eq!(item.at().as_deref(), Some("2025-01-01T10:00:00Z"));
        assert_eq!(
            item.picture().as_deref(),
            Some("https://example.invalid/p.jpg")
        );
        let item: UnifiedMsgItem = serde_json::from_value(json!({
            "time": "2025-01-01 10:00:00", "ext": "{\"alarmStartTime\":1735725600000}"
        }))
        .unwrap();
        assert_eq!(item.at_in(&utc).as_deref(), Some("2025-01-01T10:00:00Z"));
        let item: UnifiedMsgItem =
            serde_json::from_value(json!({"time": "2025-01-01T17:00:00+07:00"})).unwrap();
        assert_eq!(item.at().as_deref(), Some("2025-01-01T17:00:00+07:00"));
        let item: UnifiedMsgItem = serde_json::from_value(json!({"time": "not a time"})).unwrap();
        assert_eq!(item.at(), None);
        assert_eq!(item.picture(), None);
    }

    fn utc(_: time::OffsetDateTime) -> Option<time::UtcOffset> {
        Some(time::UtcOffset::UTC)
    }

    fn plus7(_: time::OffsetDateTime) -> Option<time::UtcOffset> {
        time::UtcOffset::from_hms(7, 0, 0).ok()
    }

    fn minus5(_: time::OffsetDateTime) -> Option<time::UtcOffset> {
        time::UtcOffset::from_hms(-5, 0, 0).ok()
    }

    /// A US-Eastern-style zone: UTC-4 from 2026-03-08 07:00 UTC to 2026-11-01 06:00 UTC,
    /// else UTC-5.
    fn eastern(t: time::OffsetDateTime) -> Option<time::UtcOffset> {
        let summer = time::macros::datetime!(2026-03-08 07:00 UTC)
            ..time::macros::datetime!(2026-11-01 06:00 UTC);
        time::UtcOffset::from_hms(if summer.contains(&t) { -4 } else { -5 }, 0, 0).ok()
    }

    fn msg(v: serde_json::Value) -> UnifiedMsgItem {
        serde_json::from_value(v).unwrap()
    }

    /// Epoch milliseconds of a UTC wall time.
    fn ms(t: time::OffsetDateTime) -> i64 {
        i64::try_from(t.unix_timestamp_nanos() / 1_000_000).unwrap()
    }

    #[test]
    fn a_true_utc_epoch_is_kept_when_time_str_agrees_in_the_pc_zone() {
        let e = ms(time::macros::datetime!(2025-01-01 03:00 UTC));
        let item = msg(json!({"time": e, "timeStr": "2025-01-01 10:00:00"}));
        assert_eq!(item.at_in(&plus7).as_deref(), Some("2025-01-01T03:00:00Z"));
        let e = ms(time::macros::datetime!(2025-01-01 15:00 UTC));
        let item = msg(json!({"time": e, "timeStr": "2025-01-01 10:00:00"}));
        assert_eq!(item.at_in(&minus5).as_deref(), Some("2025-01-01T15:00:00Z"));
    }

    #[test]
    fn a_local_clock_epoch_is_moved_to_true_utc_in_any_zone() {
        // The epoch encodes the camera's wall clock as if it were UTC; `timeStr` matches it.
        let e = ms(time::macros::datetime!(2025-01-01 10:00 UTC));
        let item = msg(json!({"time": e, "timeStr": "2025-01-01 10:00:00"}));
        assert_eq!(item.at_in(&plus7).as_deref(), Some("2025-01-01T03:00:00Z"));
        assert_eq!(item.at_in(&minus5).as_deref(), Some("2025-01-01T15:00:00Z"));
        assert_eq!(item.at_in(&utc).as_deref(), Some("2025-01-01T10:00:00Z"));
        // The same through `ext.alarmStartTime` as a wall-clock string.
        let item = msg(json!({"time": e, "ext": {"alarmStartTime": "2025-01-01 10:00:01"}}));
        assert_eq!(item.at_in(&plus7).as_deref(), Some("2025-01-01T03:00:00Z"));
    }

    #[test]
    fn local_clock_epochs_follow_daylight_saving_time() {
        let summer = ms(time::macros::datetime!(2026-07-04 10:00 UTC));
        let item = msg(json!({"time": summer, "timeStr": "2026-07-04 10:00:00"}));
        assert_eq!(
            item.at_in(&eastern).as_deref(),
            Some("2026-07-04T14:00:00Z")
        );
        let winter = ms(time::macros::datetime!(2026-01-15 10:00 UTC));
        let item = msg(json!({"time": winter, "timeStr": "2026-01-15 10:00:00"}));
        assert_eq!(
            item.at_in(&eastern).as_deref(),
            Some("2026-01-15T15:00:00Z")
        );
    }

    #[test]
    fn a_true_utc_epoch_with_a_dst_local_string_is_kept() {
        // 10:00 EDT is 14:00 UTC; a fixed UTC-5 guess would disagree, the zone rule does not.
        let e = ms(time::macros::datetime!(2026-07-04 14:00 UTC));
        let item = msg(json!({"time": e, "timeStr": "2026-07-04 10:00:00"}));
        assert_eq!(
            item.at_in(&eastern).as_deref(),
            Some("2026-07-04T14:00:00Z")
        );
    }

    #[test]
    fn an_epoch_that_matches_neither_reading_of_the_string_is_kept() {
        // Conflicting values (pyEzvizApi: real HP7 reports) keep the epoch.
        let e = ms(time::macros::datetime!(2025-01-01 05:00 UTC));
        let item = msg(json!({"time": e, "timeStr": "2025-01-01 10:00:00"}));
        assert_eq!(item.at_in(&plus7).as_deref(), Some("2025-01-01T05:00:00Z"));
    }

    #[test]
    fn a_wall_clock_string_alone_is_read_in_the_pc_zone_at_that_instant() {
        let item = msg(json!({"time": "2025-01-01 10:00:00"}));
        assert_eq!(item.at_in(&plus7).as_deref(), Some("2025-01-01T03:00:00Z"));
        assert_eq!(item.at_in(&minus5).as_deref(), Some("2025-01-01T15:00:00Z"));
        let item = msg(json!({"timeStr": "2026-07-04 10:00:00"}));
        assert_eq!(
            item.at_in(&eastern).as_deref(),
            Some("2026-07-04T14:00:00Z")
        );
        let item = msg(json!({"ext": "{\"alarmStartTime\":\"2026-01-15 10:00:00\"}"}));
        assert_eq!(
            item.at_in(&eastern).as_deref(),
            Some("2026-01-15T15:00:00Z")
        );
    }

    #[test]
    fn an_epoch_alone_is_never_shifted_by_the_pc_zone() {
        let e = ms(time::macros::datetime!(2025-01-01 10:00 UTC));
        for zone in [utc, plus7, minus5, eastern] {
            assert_eq!(
                msg(json!({"time": e})).at_in(&zone).as_deref(),
                Some("2025-01-01T10:00:00Z")
            );
        }
    }

    #[test]
    fn time_str_is_assumed_camera_local_so_a_utc_epoch_with_a_utc_time_str_is_shifted() {
        // Assumption: `timeStr` is the camera's local wall clock. A genuine UTC epoch sent
        // with a `timeStr` that is also UTC looks exactly like the legacy local-clock epoch,
        // so it is read as local and moved by the PC offset. This pins that choice.
        let e = ms(time::macros::datetime!(2025-01-01 10:00 UTC));
        let item = msg(json!({"time": e, "timeStr": "2025-01-01 10:00:00"}));
        assert_eq!(item.at_in(&plus7).as_deref(), Some("2025-01-01T03:00:00Z"));
        assert_eq!(item.at_in(&minus5).as_deref(), Some("2025-01-01T15:00:00Z"));
    }

    fn unknown(_: time::OffsetDateTime) -> Option<time::UtcOffset> {
        None
    }

    #[test]
    fn an_unknown_pc_zone_reads_local_text_as_utc() {
        let item = msg(json!({"timeStr": "2025-01-01 10:00:00"}));
        assert_eq!(
            item.at_in(&unknown).as_deref(),
            Some("2025-01-01T10:00:00Z")
        );
        let e = ms(time::macros::datetime!(2025-01-01 10:00 UTC));
        let item = msg(json!({"time": e, "timeStr": "2025-01-01 10:00:00"}));
        assert_eq!(
            item.at_in(&unknown).as_deref(),
            Some("2025-01-01T10:00:00Z")
        );
    }

    #[test]
    fn an_unknown_pc_zone_warns_once_per_flag() {
        let warned = std::sync::atomic::AtomicBool::new(false);
        let offset = time::UtcOffset::from_hms(7, 0, 0).unwrap();
        assert_eq!(zone_or_utc(Some(offset), &warned), offset);
        assert!(!warned.load(std::sync::atomic::Ordering::Relaxed));
        assert_eq!(zone_or_utc(None, &warned), time::UtcOffset::UTC);
        assert!(warned.load(std::sync::atomic::Ordering::Relaxed));
        // A second failure keeps the flag set and does not need a new warn.
        assert_eq!(zone_or_utc(None, &warned), time::UtcOffset::UTC);
        assert!(!note_unknown_zone(&warned));
    }

    #[test]
    fn unified_msg_payload_reads_message_messages_or_data_list() {
        for body in [
            json!({"message": [{"msgId": "1"}]}),
            json!({"messages": [{"msgId": "1"}]}),
            json!({"data": {"list": [{"msgId": "1"}]}}),
        ] {
            let page: UnifiedMsgPayload = serde_json::from_value(body).unwrap();
            let items = page.into_items();
            assert_eq!(items.len(), 1);
            assert_eq!(items[0].msg_id.as_deref(), Some("1"));
        }
        let page: UnifiedMsgPayload =
            serde_json::from_value(json!({"message": "ok", "messages": []})).unwrap();
        assert!(page.into_items().is_empty());
    }

    #[test]
    fn support_ext_accepts_object_or_string_and_needs_positive_value() {
        assert!(supports_ptz(Some(&json!({"154": "1"}))));
        assert!(supports_ptz(Some(&json!("{\"30\":1,\"7\":0}"))));
        assert!(supports_ptz(Some(&json!({"31": 2}))));
        assert!(!supports_ptz(Some(&json!({"154": "0", "7": "1"}))));
        assert!(!supports_ptz(Some(&json!("not json"))));
        assert!(!supports_ptz(None));
    }

    #[test]
    fn usable_ip_rejects_unspecified_and_garbage() {
        assert_eq!(
            usable_ip(Some("192.168.1.20")).as_deref(),
            Some("192.168.1.20")
        );
        assert_eq!(usable_ip(Some("0.0.0.0")), None);
        assert_eq!(usable_ip(Some("")), None);
        assert_eq!(usable_ip(Some("camera.local")), None);
        assert_eq!(usable_ip(None), None);
    }

    #[test]
    fn pagelist_tolerates_missing_and_malformed_sections() {
        let p: PagelistPayload = serde_json::from_value(json!({
            "deviceInfos": [{"deviceSerial": "FAKE0001", "status": "1"}, 7],
            "WIFI": [],
            "CONNECTION": {"FAKE0001": {"localIp": "10.0.0.2"}, "bad": 3}
        }))
        .unwrap();
        assert_eq!(p.device_infos.len(), 1);
        assert_eq!(p.device_infos[0].status, Some(1));
        assert!(p.wifi.is_empty());
        assert_eq!(
            p.connection["FAKE0001"].local_ip.as_deref(),
            Some("10.0.0.2")
        );
        assert!(p.page.is_none());
        assert!(p.switch.is_empty());
    }

    #[test]
    fn switch_rows_prefer_the_channel_scoped_value() {
        let p: PagelistPayload = serde_json::from_value(json!({
            "SWITCH": {
                "FAKE0001": [
                    {"type": 7, "enable": true},
                    {"type": "7", "enable": 0, "channelNo": 1},
                    {"type": 650, "enable": 1, "channelNo": 1},
                    {"type": 650, "enable": false},
                    {"enable": true},
                    "junk"
                ],
                "FAKE0002": "not a list"
            }
        }))
        .unwrap();
        assert_eq!(p.switch["FAKE0001"].states(), vec![(7, false), (650, true)]);
        assert!(p.switch["FAKE0002"].states().is_empty());
    }

    #[test]
    fn support_ext_has_checks_any_listed_key() {
        assert!(support_ext_has(Some(&json!({"214": "1"})), &["7", "214"]));
        assert!(!support_ext_has(Some(&json!({"214": "0"})), &["7", "214"]));
        assert!(!support_ext_has(None, &["37"]));
    }

    #[test]
    fn motion_area_parses_strictly() {
        let a =
            parse_motion_area(&json!({"data": {"width": 22, "height": 2, "area": "4194303, 1"}}))
                .unwrap();
        assert_eq!((a.width, a.height), (22, 2));
        assert_eq!(a.rows, [4_194_303, 1]);
        // Numbers given as strings are accepted, like other legacy calls.
        assert!(parse_motion_area(&json!({"width": "2", "height": "1", "area": "3"})).is_ok());
        assert_eq!(
            motion_area_string(&[3, 0, 1], 22, AreaEncoding::Decimal),
            "3,0,1"
        );
    }

    /// Base64 of raw bytes, as the camera sends `area`.
    fn b64(bytes: &[u8]) -> String {
        B64.encode(bytes)
    }

    /// The bytes of `words`, each written big-endian, one word per row (the vendor layout).
    fn be_words(words: &[u32]) -> Vec<u8> {
        words.iter().flat_map(|w| w.to_be_bytes()).collect()
    }

    fn grid_of(width: u8, height: u8, area: &str) -> Value {
        json!({"data": {"width": width, "height": height, "area": area}, "resultCode": "0"})
    }

    fn grid(area: &str) -> Value {
        grid_of(22, 18, area)
    }

    /// The columns (0 = leftmost) a row mask has set, in the internal convention: the left
    /// column is bit `width - 1`.
    fn set_columns(row: u32, width: u8) -> Vec<u8> {
        (0..width)
            .filter(|c| row >> (width - 1 - c) & 1 == 1)
            .collect()
    }

    #[test]
    fn the_owners_reply_reads_as_the_right_half() {
        // 22 x 18, 72 bytes, every row word 0x003FFC00 (bits 10..21) written big-endian. The
        // vendor puts the left column in bit 0, so these are the 12 columns on the right.
        let area = b64(&be_words(&[0x003F_FC00; 18]));
        assert_eq!(area.len(), 96);
        let got = parse_motion_area(&grid(&area)).unwrap();
        assert_eq!((got.width, got.height), (22, 18));
        assert_eq!(got.encoding, AreaEncoding::Packed);
        assert_eq!(got.rows.len(), 18);
        for row in &got.rows {
            assert_eq!(set_columns(*row, 22), (10..22).collect::<Vec<u8>>());
        }
    }

    #[test]
    fn the_least_significant_bit_is_the_left_column() {
        let left = parse_motion_area(&grid(&b64(&be_words(&[1; 18])))).unwrap();
        assert_eq!(left.rows, vec![1 << 21; 18]);
        assert_eq!(set_columns(left.rows[0], 22), vec![0]);
        let right = parse_motion_area(&grid(&b64(&be_words(&[1 << 21; 18])))).unwrap();
        assert_eq!(right.rows, vec![1; 18]);
        assert_eq!(set_columns(right.rows[0], 22), vec![21]);
    }

    #[test]
    fn a_vendor_byte_vector_is_read_and_written() {
        // Built by hand from the vendor's layout: row 0 has cells 0, 2 and 21, so its word is
        // 1 | 1 << 2 | 1 << 21 = 0x0020_0005, written big-endian as 00 20 00 05. The other
        // rows are empty. The internal mask has the left column in bit 21.
        let mut bytes = vec![0u8; 72];
        bytes[..4].copy_from_slice(&[0x00, 0x20, 0x00, 0x05]);
        let area = b64(&bytes);
        let got = parse_motion_area(&grid(&area)).unwrap();
        assert_eq!(set_columns(got.rows[0], 22), vec![0, 2, 21]);
        assert_eq!(got.rows[0], 0x28_0001);
        assert!(got.rows[1..].iter().all(|r| *r == 0));
        assert_eq!(motion_area_string(&got.rows, 22, got.encoding), area);
    }

    #[test]
    fn a_packed_area_round_trips_at_every_width() {
        for width in [1u8, 22, 32] {
            let full = u32::try_from((1u64 << width) - 1).unwrap();
            let rows = vec![0, full, 1, 1 << (width - 1), 0xA5A5_A5A5 & full];
            let text = motion_area_string(&rows, width, AreaEncoding::Packed);
            let bytes = B64.decode(&text).unwrap();
            assert_eq!(bytes.len(), rows.len() * 4, "width {width}");
            let again = parse_motion_area(&grid_of(width, 5, &text)).unwrap();
            assert_eq!(again.rows, rows, "width {width}");
            assert_eq!(again.encoding, AreaEncoding::Packed, "width {width}");
        }
    }

    #[test]
    fn a_packed_area_is_written_as_the_vendor_words() {
        // Left column only (internal bit 21) is the word 1; right column only is 1 << 21.
        let rows = [1u32 << 21, 1];
        assert_eq!(
            motion_area_string(&rows, 22, AreaEncoding::Packed),
            b64(&be_words(&[1, 1 << 21]))
        );
        // The decimal form is unchanged.
        assert_eq!(
            motion_area_string(&[3, 0, 1], 22, AreaEncoding::Decimal),
            "3,0,1"
        );
    }

    #[test]
    fn an_empty_packed_area_is_read() {
        let got = parse_motion_area(&grid(&b64(&[0u8; 72]))).unwrap();
        assert_eq!(got.rows, vec![0; 18]);
        assert_eq!(got.encoding, AreaEncoding::Packed);
    }

    #[test]
    fn a_packed_area_inside_quotes_is_read() {
        let area = b64(&be_words(&[0x003F_FC00; 18]));
        let got = parse_motion_area(&grid(&format!("\"{area}\""))).unwrap();
        assert_eq!(got.rows, vec![0xFFF; 18]);
        assert_eq!(
            packed_bytes(&json!(format!(" \"{area}\" "))).map(|b| b.len()),
            Some(72)
        );
        // A lone quote, or quotes around nothing, is not an area.
        assert_eq!(packed_bytes(&json!("\"")), None);
        assert_eq!(packed_bytes(&json!("\"\"")), None);
    }

    #[test]
    fn a_packed_area_with_a_cell_past_the_width_is_too_wide() {
        // Bit 22 is a 23rd column on a 22-column grid.
        let mut words = vec![0u32; 18];
        words[7] = 1 << 22;
        assert_eq!(
            parse_motion_area(&grid(&b64(&be_words(&words)))).map(|_| ()),
            Err(AreaReadIssue::MaskTooWide)
        );
        assert_eq!(
            parse_motion_area(&grid(&b64(&[0xFFu8; 72]))).map(|_| ()),
            Err(AreaReadIssue::MaskTooWide)
        );
        // The highest bit is a valid cell on a 32-column grid.
        assert!(
            parse_motion_area(&grid_of(32, 1, &b64(&be_words(&[1 << 31])))).is_ok(),
            "32 columns"
        );
    }

    #[test]
    fn a_packed_area_of_the_wrong_length_is_refused() {
        // 17 and 19 rows of 4 bytes for an 18-row grid.
        for len in [68, 76] {
            assert_eq!(
                parse_motion_area(&grid(&b64(&vec![0u8; len]))).map(|_| ()),
                Err(AreaReadIssue::MaskCount),
                "{len} bytes"
            );
        }
        // Not base64 at all.
        assert_eq!(
            parse_motion_area(&grid(&"%".repeat(96))).map(|_| ()),
            Err(AreaReadIssue::NotMasks)
        );
    }

    #[test]
    fn motion_area_stats_name_a_packed_area_without_values() {
        let area = b64(&be_words(&[0x003F_FC00; 18]));
        let s = motion_area_stats(&grid(&area));
        assert_eq!(s["areaChars"], "base64");
        assert_eq!(s["areaLen"], 96);
        assert_eq!(s["packedBytes"], 72);
        assert!(s.get("packing").is_none(), "{s}");
        assert!(!s.to_string().contains(&area));
    }

    #[test]
    fn motion_area_is_found_in_every_plausible_shape() {
        let small = (4, 2, vec![15, 1]);
        let wide = (22, 2, vec![4_194_303, 1]);
        for (name, body, (width, height, rows)) in [
            (
                "data wrapper",
                json!({"meta": {"code": 200}, "data": {"width": 4, "height": 2, "area": "15,1"}}),
                small.clone(),
            ),
            (
                "flat",
                json!({"width": 4, "height": 2, "area": "15,1"}),
                small.clone(),
            ),
            (
                "other wrapper",
                json!({"result": {"width": 4, "height": 2, "area": "15,1"}}),
                small.clone(),
            ),
            (
                "double wrapper",
                json!({"meta": {"code": 200}, "data": {"info": {"width": 4, "height": 2, "area": "15,1"}}}),
                small.clone(),
            ),
            (
                "json string wrapper",
                json!({"data": "{\"width\":4,\"height\":2,\"area\":\"15,1\"}"}),
                small.clone(),
            ),
            (
                "list of masks",
                json!({"data": {"width": 4, "height": 2, "area": [15, 1]}}),
                small.clone(),
            ),
            (
                "list of string masks",
                json!({"data": {"width": 4, "height": 2, "area": ["15", "1"]}}),
                small.clone(),
            ),
            (
                "other separators",
                json!({"data": {"width": 4, "height": 2, "area": "15; 1"}}),
                small.clone(),
            ),
            (
                "case and names",
                json!({"data": {"Columns": "4", "Rows": 2, "AreaData": "15,1"}}),
                small.clone(),
            ),
            (
                // The key names and JSON types the owner's bridge log recorded.
                "logged shape with resultCode and resultDes",
                json!({"data": {"width": 22, "height": 2, "area": "4194303,1"}, "resultCode": "200", "resultDes": "ok"}),
                wide.clone(),
            ),
            (
                // Not seen in a real reply; tolerated because the log cannot rule it out.
                "area string with JSON quotes",
                json!({"data": {"width": 22, "height": 2, "area": "\"4194303,1\""}, "resultCode": "200"}),
                wide.clone(),
            ),
        ] {
            let a = parse_motion_area(&body).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!((a.width, a.height), (width, height), "{name}");
            assert_eq!(a.rows, rows, "{name}");
        }
    }

    #[test]
    fn motion_area_refusals_name_the_reason() {
        use AreaReadIssue::*;
        for (bad, why) in [
            (json!({"meta": {"code": 200}}), NoGrid),
            (Value::Null, NoGrid),
            (json!({"data": {"width": 2, "height": 1}}), NoGrid),
            (
                json!({"data": {"width": 0, "height": 1, "area": "0"}}),
                GridSize,
            ),
            (
                json!({"data": {"width": 33, "height": 1, "area": "0"}}),
                GridSize,
            ),
            (
                json!({"data": {"width": 4, "height": 99, "area": "0"}}),
                GridSize,
            ),
            (
                json!({"data": {"width": "x", "height": 1, "area": "0"}}),
                GridSize,
            ),
            (
                json!({"data": {"width": 2, "height": 1, "area": "x"}}),
                NotMasks,
            ),
            (
                json!({"data": {"width": 22, "height": 1, "area": "3fffff"}}),
                NotMasks,
            ),
            (
                json!({"data": {"width": 4, "height": 1, "area": [-1]}}),
                NotMasks,
            ),
            (
                json!({"data": {"width": 4, "height": 1, "area": [1.5]}}),
                NotMasks,
            ),
            (
                json!({"data": {"width": 4, "height": 1, "area": {"a": 1}}}),
                NotMasks,
            ),
            (
                json!({"data": {"width": 2, "height": 2, "area": "3"}}),
                MaskCount,
            ),
            (
                json!({"data": {"width": 4, "height": 2, "area": [15]}}),
                MaskCount,
            ),
            (
                json!({"data": {"width": 4, "height": 1, "area": ""}}),
                MaskCount,
            ),
            (
                json!({"data": {"width": 2, "height": 1, "area": "4"}}),
                MaskTooWide,
            ),
            (
                json!({"data": {"width": 4, "height": 1, "area": [16]}}),
                MaskTooWide,
            ),
            // A 22-column row left-aligned in 32 bits.
            (
                json!({"data": {"width": 22, "height": 1, "area": "4294966272"}}),
                MaskTooWide,
            ),
        ] {
            assert_eq!(parse_motion_area(&bad).map(|_| ()), Err(why), "{bad}");
        }
    }

    #[test]
    fn motion_area_stats_count_without_values() {
        let s = motion_area_stats(
            &json!({"data": {"width": 22, "height": 18, "area": "4194303,1,4294966272"}, "resultCode": "200"}),
        );
        assert_eq!(
            s,
            json!({"grid": true, "width": 22, "height": 18, "areaType": "string", "areaLen": 20,
                   "areaChars": "digits", "masks": 3, "maxMaskBits": 32})
        );
        let hex = motion_area_stats(&json!({"width": 22, "height": 1, "area": "3fffff"}));
        assert_eq!(hex["areaChars"], "hex");
        assert_eq!(hex["masks"], Value::Null);
        assert_eq!(
            motion_area_stats(&json!({"data": {}})),
            json!({"grid": false})
        );
        // No mask value ever reaches the line.
        assert!(!s.to_string().contains("4194303"));
    }

    #[test]
    fn motion_area_stats_class_every_splittable_area_as_digits() {
        // Every separator `area_masks` accepts keeps a parseable area out of `other`.
        for area in [
            "1,2", "1;2", "1 2", "1	2", "1
2", "1
2", " 1 , 2 ", "\"1,2\"",
        ] {
            let body = json!({"width": 4, "height": 2, "area": area});
            assert!(parse_motion_area(&body).is_ok(), "{area:?}");
            let stats = motion_area_stats(&body);
            assert_ne!(stats["areaChars"], "other", "{area:?}");
            assert_eq!(stats["masks"], 2, "{area:?}");
        }
        let tab = motion_area_stats(&json!({"width": 4, "height": 2, "area": "1	2"}));
        assert_eq!(tab["areaChars"], "digitsAndSeparators");
        let other = motion_area_stats(&json!({"width": 4, "height": 1, "area": "1|2"}));
        assert_eq!(other["areaChars"], "other");
    }

    #[test]
    fn motion_area_stats_log_only_plausible_grid_edges() {
        for (width, height, logged_width, logged_height) in [
            (json!(0), json!(64), json!(0), json!(64)),
            (json!(65), json!(-1), json!("large"), json!("large")),
            (
                json!(9_123_456_789_i64),
                json!("18"),
                json!("large"),
                json!(18),
            ),
            (json!(null), json!("x"), Value::Null, Value::Null),
        ] {
            let stats = motion_area_stats(&json!({"width": width, "height": height, "area": "1"}));
            assert_eq!(stats["width"], logged_width, "{width}");
            assert_eq!(stats["height"], logged_height, "{height}");
        }
    }

    #[test]
    fn feature_video_entry_handles_video_variants_and_local_index_deterministically() {
        // Nested Video_1 under localIndex "2".
        let nested = json!({
            "2": {
                "Audio": {},
                "Video_1": { "VideoAdjustment": { "ImageFlip": { "enabled": true } } }
            }
        });
        let (res, idx, map) = feature_video_entry(Some(&nested)).expect("video entry");
        assert_eq!((res.as_str(), idx.as_str()), ("Video_1", "2"));
        assert!(map.contains_key("VideoAdjustment"));

        // Top-level Video_1 defaults local_index to "1".
        let flat = json!({
            "Video_1": { "VideoAdjustment": { "ImageFlip": { "enabled": false } } }
        });
        let (res, idx, _) = feature_video_entry(Some(&flat)).expect("flat video entry");
        assert_eq!((res.as_str(), idx.as_str()), ("Video_1", "1"));

        // Arbitrary Video* prefix with deterministic total-order sorting across numeric localIndex keys.
        let multi = json!({
            "10": { "Video_2": { "a": 1 } },
            "2": { "VideoCustom": { "b": 2 }, "Video": { "c": 3 } }
        });
        let entries: Vec<(String, String)> = feature_video_entries(Some(&multi))
            .into_iter()
            .map(|(r, i, _)| (r, i))
            .collect();
        assert_eq!(
            entries,
            vec![
                ("Video".to_string(), "2".to_string()),
                ("VideoCustom".to_string(), "2".to_string()),
                ("Video_2".to_string(), "10".to_string()),
            ]
        );

        // Path-traversal keys are rejected.
        let unsafe_keys = json!({
            "../1": { "Video_1": { "a": 1 } },
            "1": { "Video/../evil": { "a": 1 } }
        });
        assert!(feature_video_entry(Some(&unsafe_keys)).is_none());
    }

    #[test]
    fn feature_video_entries_requires_numeric_local_index() {
        let mixed = json!({
            "1a": { "Video_1": { "a": 1 } },
            "Audio": { "Video": { "b": 2 } },
            "+1": { "Video_1": { "c": 3 } },
            "v1": { "Video_1": { "d": 4 } },
            "2": { "Video_1": { "e": 5 } }
        });
        let entries: Vec<(String, String)> = feature_video_entries(Some(&mixed))
            .into_iter()
            .map(|(r, i, _)| (r, i))
            .collect();
        assert_eq!(entries, vec![("Video_1".to_string(), "2".to_string())]);
    }

    #[test]
    fn feature_info_shape_keeps_resource_keys_and_hides_values_and_serials() {
        let fi = json!({
            "1": {
                "Video_1": {
                    "VideoAdjustment": { "ImageFlip": { "enabled": true } }
                }
            },
            "FAKE0001": { "secret": "SENTINEL-VAL" }
        });
        let shape = feature_info_shape(&fi);
        assert!(shape.contains("Video_1"), "{shape}");
        assert!(shape.contains("VideoAdjustment"), "{shape}");
        assert!(shape.contains("ImageFlip"), "{shape}");
        assert!(!shape.contains("FAKE0001"), "{shape}");
        assert!(!shape.contains("SENTINEL-VAL"), "{shape}");
        assert!(!shape.contains("true"), "{shape}");

        // JSON-encoded string FEATURE_INFO is unwrapped before describing shape.
        let as_str = Value::String(fi.to_string());
        let str_shape = feature_info_shape(&as_str);
        assert!(str_shape.contains("Video_1"), "{str_shape}");
        assert!(!str_shape.contains("FAKE0001"), "{str_shape}");
    }
}
