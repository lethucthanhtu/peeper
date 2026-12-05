//! Device control calls: switches (privacy, sleep, tracking, alarm light), the siren,
//! image flip, motion detection sensitivity, keyValue (human/vehicle detection and
//! `NightVision_Model`), and IoT feature endpoints (smart fill light and IoT image flip).
//! Request shapes follow pyezvizapi; see `docs/recon/ezviz-quick-controls.md`.

use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

use super::super::wire::{
    SwitchList, decode_json_object, describe_shape, feature_video_section, meta_code,
    motion_area_stats, parse_motion_area, parse_sensitivity, status_optionals, support_ext_has,
    value_as_bool, value_as_i64,
};
use super::{HttpApi, MAX_PAGES, Reply, unreadable, valid_serial};
use crate::api::http::map_code;
use crate::api::{
    ApiError, CloudArea, CloudControls, CloudNightVision, CloudOptionals, CloudSwitch, IR_SWITCH,
    Session,
};

/// `supportExt` keys: siren (SupportAlarmVoice 7, SupportSiren 214).
const SIREN_KEYS: [&str; 2] = ["7", "214"];
/// `supportExt` key: alarm light (SupportAlarmLight 113).
const ALARM_LIGHT_KEYS: [&str; 1] = ["113"];
/// `supportExt` key: centre mirror, i.e. flip 180° (SupportMirrorCenter 37).
const FLIP_KEYS: [&str; 1] = ["37"];
/// `supportExt` key: sensitivity adjustment (SupportSensibilityAdjust 61).
const SENSITIVITY_KEYS: [&str; 1] = ["61"];
/// `supportExt` keys: human detection (224, 244, 302).
const HUMAN_DETECT_KEYS: [&str; 3] = ["224", "244", "302"];
/// `supportExt` key: advanced detection / vehicle (SupportAdvancedDetectType 793).
const VEHICLE_DETECT_KEYS: [&str; 1] = ["793"];
/// `supportExt` keys: night vision mode (SupportNightVisionMode 206, SupportSmartNightVision 274).
const NIGHT_VISION_KEYS: [&str; 2] = ["206", "274"];
/// `supportExt` key: close infrared light (SupportCloseInfraredLight 48).
const CLOSE_IR_KEYS: [&str; 1] = ["48"];

/// `sendAlarm` form value that starts the siren.
const SIREN_ON: &str = "2";
/// `sendAlarm` form value that stops the siren.
const SIREN_OFF: &str = "1";

/// Parses `STATUS.optionals`, `FEATURE_INFO` and `SWITCH` rows for one camera.
pub(super) fn parse_optionals(
    status: Option<&Value>,
    feature_info: Option<&Value>,
    switches: Option<&SwitchList>,
) -> CloudOptionals {
    let opt = status_optionals(status);
    let night_vision = opt
        .as_ref()
        .and_then(|m| m.get("NightVision_Model"))
        .and_then(decode_json_object)
        .and_then(|nv| {
            let graphic_type = nv
                .get("graphicType")
                .and_then(value_as_i64)
                .and_then(|n| u8::try_from(n).ok())?;
            let luminance = nv
                .get("luminance")
                .and_then(value_as_i64)
                .and_then(|n| u32::try_from(n).ok())
                .unwrap_or(40);
            let duration = nv
                .get("duration")
                .and_then(value_as_i64)
                .and_then(|n| u32::try_from(n).ok())
                .unwrap_or(60);
            Some(CloudNightVision {
                graphic_type,
                luminance,
                duration,
            })
        });
    let human_detect_type = opt
        .as_ref()
        .and_then(|m| m.get("Alarm_DetectHumanCar"))
        .and_then(decode_json_object)
        .and_then(|m| m.get("type").and_then(value_as_i64));
    let vehicle_detect_type = opt
        .as_ref()
        .and_then(|m| m.get("Alarm_AdvancedDetect"))
        .and_then(decode_json_object)
        .and_then(|m| m.get("type").and_then(value_as_i64));

    let video = feature_video_section(feature_info);
    let smart_fill_light = video
        .as_ref()
        .and_then(|v| v.get("SupplementLightMgr"))
        .and_then(decode_json_object)
        .and_then(|m| {
            m.get("ImageSupplementLightModeSwitchParams")
                .and_then(decode_json_object)
        })
        .map(|p| p.get("enabled").and_then(value_as_bool).unwrap_or(false));
    let image_flip_iot = video
        .as_ref()
        .and_then(|v| v.get("VideoAdjustment"))
        .and_then(decode_json_object)
        .and_then(|m| m.get("ImageFlip").and_then(decode_json_object))
        .and_then(|p| p.get("enabled").and_then(value_as_bool));

    CloudOptionals {
        night_vision,
        human_detect_type,
        vehicle_detect_type,
        smart_fill_light,
        image_flip_iot,
        switches: switches.map(to_switches).unwrap_or_default(),
    }
}

/// What one pagelist entry says about a camera's controls.
pub(super) fn from_page(
    support_ext: Option<&Value>,
    switches: Option<&SwitchList>,
    status: Option<&Value>,
    feature_info: Option<&Value>,
) -> CloudControls {
    let opt = parse_optionals(status, feature_info, switches);
    let has_ir_switch = opt.switches.iter().any(|w| w.kind == IR_SWITCH);
    CloudControls {
        switches: opt.switches,
        siren: support_ext_has(support_ext, &SIREN_KEYS),
        alarm_light: support_ext_has(support_ext, &ALARM_LIGHT_KEYS),
        image_flip: support_ext_has(support_ext, &FLIP_KEYS) || opt.image_flip_iot.is_some(),
        detection_sensitivity: support_ext_has(support_ext, &SENSITIVITY_KEYS),
        human_detection: support_ext_has(support_ext, &HUMAN_DETECT_KEYS)
            || opt.human_detect_type.is_some(),
        vehicle_detection: support_ext_has(support_ext, &VEHICLE_DETECT_KEYS)
            || opt.vehicle_detect_type.is_some(),
        night_vision_model: support_ext_has(support_ext, &NIGHT_VISION_KEYS)
            || opt.night_vision.is_some(),
        night_vision_off: support_ext_has(support_ext, &CLOSE_IR_KEYS) || has_ir_switch,
        smart_fill_light: opt.smart_fill_light.is_some(),
        image_flip_iot: opt.image_flip_iot.is_some(),
        // Defence mode: available when the group switchDefenceMode endpoint exists
        // This is not detectable from device-level APIs; we'll enable it based on account-level check
        defence_mode: false,
        detection_area: support_ext_has(support_ext, &SENSITIVITY_KEYS),
    }
}

fn to_switches(list: &SwitchList) -> Vec<CloudSwitch> {
    list.states()
        .into_iter()
        .map(|(kind, on)| CloudSwitch { kind, on })
        .collect()
}

pub(super) fn check_serial(serial: &str) -> Result<(), ApiError> {
    if valid_serial(serial) {
        Ok(())
    } else {
        Err(ApiError::Protocol("invalid device serial".into()))
    }
}

/// Whether `area` is a form the area write sends: comma-separated decimal masks, or base64
/// (the alphabet only, a multiple of four characters). Anything else is refused before the
/// call, so a stray character never reaches the camera.
fn is_area_text(area: &str) -> bool {
    let decimal = !area.is_empty() && area.bytes().all(|b| b.is_ascii_digit() || b == b',');
    let base64 = !area.is_empty()
        && area.len().is_multiple_of(4)
        && area
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='));
    decimal || base64
}

/// 2009 is "device not reachable" on the device calls.
pub(super) fn device_call(result: Result<Value, ApiError>) -> Result<(), ApiError> {
    match result {
        Ok(_) => Ok(()),
        Err(ApiError::Vendor { code }) if code == "2009" => Err(ApiError::DeviceOffline),
        Err(e) => Err(e),
    }
}

impl HttpApi {
    /// The `SWITCH` rows of one camera, read from the device list. A camera the
    /// list does not have reports no switches.
    pub(super) async fn switches_impl(
        &self,
        session: &Session,
        serial: &str,
    ) -> Result<Vec<CloudSwitch>, ApiError> {
        check_serial(serial)?;
        let host = Self::session_host(session)?;
        for page_no in 0..MAX_PAGES {
            let page = self
                .pagelist_page(session, &host, page_no, "SWITCH")
                .await?;
            if let Some(list) = page.switch.get(serial) {
                return Ok(to_switches(list));
            }
            if !page.page.as_ref().is_some_and(|p| p.has_next) {
                break;
            }
        }
        Ok(Vec::new())
    }

    /// `PUT /v3/devices/{serial}/0/{enable}/{type}/switchStatus`, no body.
    pub(super) async fn set_switch_impl(
        &self,
        session: &Session,
        serial: &str,
        kind: u32,
        on: bool,
    ) -> Result<(), ApiError> {
        check_serial(serial)?;
        let host = Self::session_host(session)?;
        let enable = u8::from(on);
        let path = format!("/v3/devices/{serial}/0/{enable}/{kind}/switchStatus");
        let rb = self.builder(
            Method::PUT,
            &host,
            &path,
            &session.feature_code,
            Some(&session.session_id),
        )?;
        device_call(self.authorised(rb).await)
    }

    /// `PUT /v3/devices/{serial}/0/sendAlarm` with `enable` 2 (start) or 1 (stop).
    pub(super) async fn siren_impl(
        &self,
        session: &Session,
        serial: &str,
        on: bool,
    ) -> Result<(), ApiError> {
        check_serial(serial)?;
        let host = Self::session_host(session)?;
        let path = format!("/v3/devices/{serial}/0/sendAlarm");
        let enable = if on { SIREN_ON } else { SIREN_OFF };
        let rb = self
            .builder(
                Method::PUT,
                &host,
                &path,
                &session.feature_code,
                Some(&session.session_id),
            )?
            .form(&[("enable", enable)]);
        device_call(self.authorised(rb).await)
    }

    /// `PUT /v3/basics/v1/devices/{serial}/1/CENTER/mirror`, no body: flips the
    /// picture 180° from whatever it is now.
    pub(super) async fn flip_impl(&self, session: &Session, serial: &str) -> Result<(), ApiError> {
        check_serial(serial)?;
        let host = Self::session_host(session)?;
        let path = format!("/v3/basics/v1/devices/{serial}/1/CENTER/mirror");
        let rb = self.builder(
            Method::PUT,
            &host,
            &path,
            &session.feature_code,
            Some(&session.session_id),
        )?;
        device_call(self.authorised(rb).await)
    }

    /// `GET /v3/devconfig/v1/sensitivity/{serial}/1` — reads motion detection sensitivity (1..=6).
    pub(super) async fn sensitivity_impl(
        &self,
        session: &Session,
        serial: &str,
    ) -> Result<u8, ApiError> {
        check_serial(serial)?;
        let host = Self::session_host(session)?;
        let path = format!("/v3/devconfig/v1/sensitivity/{serial}/1");
        let rb = self.builder(
            Method::GET,
            &host,
            &path,
            &session.feature_code,
            Some(&session.session_id),
        )?;
        let reply = match self.read_reply(rb, "sensitivity").await {
            Ok(v) => v,
            Err(ApiError::Vendor { code }) if code == "2009" => {
                return Err(ApiError::DeviceOffline);
            }
            Err(e) => return Err(e),
        };
        parse_sensitivity(&reply.body).ok_or_else(|| unreadable("sensitivity", &reply))
    }

    /// `PUT /v3/devconfig/v1/sensitivity/{serial}/1/0/{val}` — sets motion sensitivity (1..=6).
    pub(super) async fn set_sensitivity_impl(
        &self,
        session: &Session,
        serial: &str,
        level: u8,
    ) -> Result<(), ApiError> {
        check_serial(serial)?;
        if !(1..=6).contains(&level) {
            return Err(ApiError::Protocol("sensitivity must be 1..=6".into()));
        }
        let host = Self::session_host(session)?;
        let path = format!("/v3/devconfig/v1/sensitivity/{serial}/1/0/{level}");
        let rb = self.builder(
            Method::PUT,
            &host,
            &path,
            &session.feature_code,
            Some(&session.session_id),
        )?;
        device_call(self.authorised(rb).await)
    }

    /// `POST /api/device/queryMotionDetectArea` (form `subSerial`, `channelNo`): the legacy
    /// call EZVIZ Studio uses. Replies `data.{width,height,area}`.
    pub(super) async fn motion_area_impl(
        &self,
        session: &Session,
        serial: &str,
    ) -> Result<CloudArea, ApiError> {
        check_serial(serial)?;
        let host = Self::session_host(session)?;
        let rb = self
            .builder(
                Method::POST,
                &host,
                "/api/device/queryMotionDetectArea",
                &session.feature_code,
                Some(&session.session_id),
            )?
            .form(&[("subSerial", serial), ("channelNo", "1")]);
        let reply = match self.read_reply(rb, "motion area").await {
            Ok(v) => v,
            Err(ApiError::Vendor { code }) if code == "2009" => {
                return Err(ApiError::DeviceOffline);
            }
            Err(e) => return Err(e),
        };
        // Counts only (grid size, mask count and width, character classes), never the
        // area itself: enough to tell which check refuses a reply (ADR-0027).
        let shape = describe_shape(&reply.body);
        let code = meta_code(&reply.body);
        crate::log::log(
            "info",
            "motion area reply",
            json!({
                "httpStatus": reply.status.as_u16(),
                "code": code,
                "shape": shape,
                "stats": motion_area_stats(&reply.body),
            }),
        );
        parse_motion_area(&reply.body).map_err(|issue| {
            crate::log::log(
                "warn",
                "unreadable cloud response",
                json!({
                    "call": "motion area",
                    "httpStatus": reply.status.as_u16(),
                    "code": code,
                    "shape": shape,
                    "issue": issue.vendor_code(),
                }),
            );
            ApiError::Vendor {
                code: issue.vendor_code().into(),
            }
        })
    }

    /// `POST /api/device/configMotionDetectArea` (form `subSerial`, `channelNo`, `area`).
    pub(super) async fn set_motion_area_impl(
        &self,
        session: &Session,
        serial: &str,
        area: &str,
    ) -> Result<(), ApiError> {
        check_serial(serial)?;
        if !is_area_text(area) {
            return Err(ApiError::Protocol(
                "motion area must be comma-separated masks or base64 row words".into(),
            ));
        }
        let host = Self::session_host(session)?;
        let rb = self
            .builder(
                Method::POST,
                &host,
                "/api/device/configMotionDetectArea",
                &session.feature_code,
                Some(&session.session_id),
            )?
            .form(&[("subSerial", serial), ("channelNo", "1"), ("area", area)]);
        device_call(self.authorised(rb).await)
    }

    /// Reads `STATUS`, `FEATURE_INFO` and `SWITCH` for one camera from pagelist.
    pub(super) async fn optionals_impl(
        &self,
        session: &Session,
        serial: &str,
    ) -> Result<CloudOptionals, ApiError> {
        check_serial(serial)?;
        let host = Self::session_host(session)?;
        for page_no in 0..MAX_PAGES {
            let page = self
                .pagelist_page(session, &host, page_no, "STATUS,FEATURE_INFO,SWITCH")
                .await?;
            let found = page.status.contains_key(serial)
                || page.feature_info.contains_key(serial)
                || page.switch.contains_key(serial);
            if found {
                return Ok(parse_optionals(
                    page.status.get(serial),
                    page.feature_info.get(serial),
                    page.switch.get(serial),
                ));
            }
            if !page.page.as_ref().is_some_and(|p| p.has_next) {
                break;
            }
        }
        Ok(CloudOptionals::default())
    }

    /// `PUT /v3/devconfig/v1/keyValue/{serial}/1/op` with form `key` and `value`.
    pub(super) async fn set_key_value_impl(
        &self,
        session: &Session,
        serial: &str,
        key: &str,
        value: &str,
    ) -> Result<(), ApiError> {
        check_serial(serial)?;
        let host = Self::session_host(session)?;
        let path = format!("/v3/devconfig/v1/keyValue/{serial}/1/op");
        let rb = self
            .builder(
                Method::PUT,
                &host,
                &path,
                &session.feature_code,
                Some(&session.session_id),
            )?
            .form(&[("key", key), ("value", value)]);
        device_call(self.authorised(rb).await)
    }

    /// `PUT /v3/iot-feature/feature/{SERIAL}/Video/1/SupplementLightMgr/ImageSupplementLightModeSwitchParams`.
    pub(super) async fn set_smart_fill_light_impl(
        &self,
        session: &Session,
        serial: &str,
        enabled: bool,
    ) -> Result<(), ApiError> {
        check_serial(serial)?;
        let host = Self::session_host(session)?;
        let upper = serial.to_ascii_uppercase();
        let path = format!(
            "/v3/iot-feature/feature/{upper}/Video/1/SupplementLightMgr/ImageSupplementLightModeSwitchParams"
        );
        let mode = if enabled {
            "eventIntelligence"
        } else {
            "irLight"
        };
        let rb = self
            .builder(
                Method::PUT,
                &host,
                &path,
                &session.feature_code,
                Some(&session.session_id),
            )?
            .json(&json!({
                "value": {
                    "enabled": enabled,
                    "supplementLightSwitchMode": mode,
                }
            }));
        device_call(self.authorised(rb).await)
    }

    /// `PUT /v3/iot-feature/feature/{SERIAL}/Video/1/VideoAdjustment/ImageFlip`.
    pub(super) async fn set_image_flip_iot_impl(
        &self,
        session: &Session,
        serial: &str,
        enabled: bool,
    ) -> Result<(), ApiError> {
        check_serial(serial)?;
        let host = Self::session_host(session)?;
        let upper = serial.to_ascii_uppercase();
        let path = format!("/v3/iot-feature/feature/{upper}/Video/1/VideoAdjustment/ImageFlip");
        let rb = self
            .builder(
                Method::PUT,
                &host,
                &path,
                &session.feature_code,
                Some(&session.session_id),
            )?
            .json(&json!({ "value": { "enabled": enabled } }));
        device_call(self.authorised(rb).await)
    }

    /// `PUT /v3/iot-feature/action/{SERIAL}/Video_1/1/PTZManualCtrl/CtrlPTZ3DPosition`
    /// Centres the camera on normalized frame coordinates `(x, y)` in `0.0..=1.0`.
    pub(super) async fn ptz_point_impl(
        &self,
        session: &Session,
        serial: &str,
        x: f64,
        y: f64,
    ) -> Result<(), ApiError> {
        check_serial(serial)?;
        if !x.is_finite()
            || !y.is_finite()
            || !(0.0..=1.0).contains(&x)
            || !(0.0..=1.0).contains(&y)
        {
            return Err(ApiError::Protocol(
                "point coordinates must be in 0..=1".into(),
            ));
        }
        let host = Self::session_host(session)?;
        let upper = serial.to_ascii_uppercase();
        let path =
            format!("/v3/iot-feature/action/{upper}/Video_1/1/PTZManualCtrl/CtrlPTZ3DPosition");
        let rb = self
            .builder(
                Method::PUT,
                &host,
                &path,
                &session.feature_code,
                Some(&session.session_id),
            )?
            .json(&json!({
                "positionCtrlType": "point",
                "zoomType": "zoomIn",
                "positionPoint": { "x": x, "y": y },
                "positionRect": { "height": 1.0, "width": 1.0, "x": 0.0, "y": 0.0 }
            }));
        device_call(self.authorised(rb).await)
    }

    /// `POST /v3/userdevices/v1/group/switchDefenceMode` — switch defence mode for a group.
    /// mode: 0=off, 1=away, 2=home/sleep
    pub(super) async fn switch_defence_mode_impl(
        &self,
        session: &Session,
        group_id: i64,
        mode: u8,
    ) -> Result<(), ApiError> {
        let host = Self::session_host(session)?;
        let rb = self
            .builder(
                Method::POST,
                &host,
                "/v3/userdevices/v1/group/switchDefenceMode",
                &session.feature_code,
                Some(&session.session_id),
            )?
            .json(&json!({ "groupId": group_id, "mode": mode }));
        device_call(self.authorised(rb).await)
    }

    /// `GET /api/device/defence/plan2` — read defence schedule for a device.
    pub(super) async fn defence_schedule_impl(
        &self,
        session: &Session,
        serial: &str,
    ) -> Result<Value, ApiError> {
        check_serial(serial)?;
        let host = Self::session_host(session)?;
        let rb = self
            .builder(
                Method::GET,
                &host,
                "/api/device/defence/plan2",
                &session.feature_code,
                Some(&session.session_id),
            )?
            .query(&[("deviceSerial", serial)]);
        let (status, bytes) = self.exec_capped(rb, 64 * 1024).await?;
        let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        if status != StatusCode::OK {
            return Err(ApiError::Offline(format!(
                "defence schedule HTTP {}",
                status.as_u16()
            )));
        }
        let reply = Reply {
            status,
            body: body.clone(),
        };
        let code = reply.code()?;
        if code != 200 {
            return Err(map_code(code));
        }
        Ok(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_area_write_takes_decimal_masks_or_base64_and_nothing_else() {
        for ok in ["1,2,3", "7", "AAAAAAAAAAA=", "dGVzdA==", "+/+/", "a1b2"] {
            assert!(is_area_text(ok), "{ok}");
        }
        for bad in [
            "", "1,a", "1;2", "-1", "abc", "ab=", "AA AA", "AAA%", "a,b,c,d", "AAAA\n",
        ] {
            assert!(!is_area_text(bad), "{bad:?}");
        }
    }

    #[test]
    fn support_ext_and_switch_rows_become_controls() {
        let list: SwitchList =
            serde_json::from_value(json!([{"type": 7, "enable": 1}, {"type": 303, "enable": 0}]))
                .unwrap();
        let status = json!({
            "optionals": "{\"NightVision_Model\":{\"graphicType\":2,\"luminance\":50,\"duration\":45},\"Alarm_DetectHumanCar\":{\"type\":1}}"
        });
        let feat = json!({
            "1": {
                "Video": {
                    "SupplementLightMgr": {
                        "ImageSupplementLightModeSwitchParams": { "enabled": true }
                    },
                    "VideoAdjustment": {
                        "ImageFlip": { "enabled": true }
                    }
                }
            }
        });
        let c = from_page(
            Some(&json!({"214": "1", "37": "1", "61": "1", "224": "1", "206": "1"})),
            Some(&list),
            Some(&status),
            Some(&feat),
        );
        assert_eq!(
            c.switches,
            vec![
                CloudSwitch { kind: 7, on: true },
                CloudSwitch {
                    kind: 303,
                    on: false
                }
            ]
        );
        assert!(c.siren && c.image_flip && !c.alarm_light);
        assert!(c.detection_sensitivity && c.human_detection && !c.vehicle_detection);
        assert!(c.night_vision_model && c.smart_fill_light && c.image_flip_iot);
        assert_eq!(from_page(None, None, None, None), CloudControls::default());
    }
}
