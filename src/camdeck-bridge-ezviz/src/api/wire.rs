//! Serde shapes of the EZVIZ cloud JSON responses. Everything is optional and
//! tolerant: a missing or oddly typed field degrades to "unknown", never a panic.
//!
//! No type here derives `Debug`: login and refresh payloads carry session ids.

use std::collections::HashMap;
use std::net::IpAddr;

use serde::Deserialize;
use serde::de::{DeserializeOwned, Deserializer};
use serde_json::Value;

/// Result code of a response: `meta.code`, or `resultCode` on the few calls that
/// use it (where `0` means success and is reported as 200).
pub(crate) fn meta_code(body: &Value) -> Option<i64> {
    if let Some(code) = body
        .get("meta")
        .and_then(|m| m.get("code"))
        .and_then(as_i64)
    {
        return Some(code);
    }
    match body.get("resultCode").and_then(as_i64)? {
        0 => Some(200),
        other => Some(other),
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

/// Extracts the first `Video` object nested under `FEATURE_INFO[serial]` (keyed by local index).
pub(crate) fn feature_video_section(
    feature_info: Option<&Value>,
) -> Option<serde_json::Map<String, Value>> {
    let root = feature_info.and_then(decode_json_object)?;
    if let Some(video) = root.get("Video").and_then(decode_json_object) {
        return Some(video);
    }
    for val in root.values() {
        if let Some(entry) = decode_json_object(val)
            && let Some(video) = entry.get("Video").and_then(decode_json_object)
        {
            return Some(video);
        }
    }
    None
}

/// Parses the sensitivity level (`1..=6`) from `GET /v3/devconfig/v1/sensitivity/{serial}/{chn}`.
pub(crate) fn parse_sensitivity(body: &Value) -> Option<u8> {
    let candidates = [
        body.get("value"),
        body.get("sensitivity"),
        body.get("data").and_then(|d| d.get("value")),
        body.get("data").and_then(|d| d.get("sensitivity")),
        body.get("sensitivityList")
            .and_then(Value::as_array)
            .and_then(|arr| arr.first())
            .and_then(|item| item.get("value")),
        body.get("data")
            .and_then(|d| d.get("sensitivityList"))
            .and_then(Value::as_array)
            .and_then(|arr| arr.first())
            .and_then(|item| item.get("value")),
    ];
    for c in candidates.into_iter().flatten() {
        if let Some(n) = as_i64(c)
            && (1..=6).contains(&n)
        {
            return u8::try_from(n).ok();
        }
    }
    None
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
    /// Preferred vendor sub-type hint, when present.
    #[serde(rename = "subType", deserialize_with = "lenient_string")]
    pub sub_type: Option<String>,
    /// Fallback hint when `subType` is absent.
    #[serde(rename = "alertType", deserialize_with = "lenient_string")]
    pub alert_type: Option<String>,
    #[serde(rename = "picUrl", deserialize_with = "lenient_string")]
    pub pic_url: Option<String>,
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
    /// `ext.alarmType` as a string, whether `ext` is an object or a JSON-encoded string.
    pub fn alarm_type(&self) -> Option<String> {
        let parsed;
        let ext = match &self.ext {
            serde_json::Value::String(raw) => {
                parsed = serde_json::from_str::<serde_json::Value>(raw).ok()?;
                &parsed
            }
            other => other,
        };
        match ext.get("alarmType")? {
            serde_json::Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
            serde_json::Value::Number(n) if n.as_i64() != Some(0) => Some(n.to_string()),
            _ => None,
        }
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

#[derive(Deserialize, Default)]
#[serde(default)]
pub(crate) struct UnifiedMsgData {
    #[serde(deserialize_with = "lenient_vec")]
    pub list: Vec<UnifiedMsgItem>,
}

/// One page of `GET /v3/unifiedmsg/list`.
#[derive(Deserialize, Default)]
#[serde(default)]
pub(crate) struct UnifiedMsgPayload {
    pub data: Option<UnifiedMsgData>,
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
        assert_eq!(meta_code(&json!({"x": 1})), None);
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
}
