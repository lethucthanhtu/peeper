//! Device controls behind `settings.get` / `settings.set` (bridge protocol §8.1):
//!
//! - Privacy, auto tracking and alarm light are cloud switches (`SWITCH` rows).
//! - Motion detection sensitivity uses `/v3/devconfig/v1/sensitivity/`.
//! - Human/vehicle detection and `NightVision_Model` use `/v3/devconfig/v1/keyValue/`.
//! - Smart fill light uses `/v3/iot-feature/feature/` when reported in `FEATURE_INFO`.
//! - Siren uses `sendAlarm` and automatically expires after [`SIREN_AUTO_STOP`] so the UI
//!   matches the camera after its alarm stops.
//! - Image flip reads back real state via IoT `VideoAdjustment.ImageFlip` when reported,
//!   otherwise falls back to `CENTER/mirror` with last-sent state.
//! - The motion detection area uses the legacy `queryMotionDetectArea` /
//!   `configMotionDetectArea` calls; writes are fail-safe (see [`Controls::set`]).
//!   Vendor details: `docs/recon/detection-area.md`.
//!
//! Vendor details: `docs/recon/ezviz-quick-controls.md`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use camdeck_bridge::proto::methods::{
    AreaKind, ControlCaps, DetectionAreaValue, SettingKey, SettingResult, SettingValue,
};
use camdeck_bridge_sdk::{RpcError, invalid_params, lock, not_supported};
use serde_json::json;
use tokio::time::Instant;

use crate::api::wire::motion_area_string;
use crate::api::{
    ALARM_LIGHT, ApiError, AreaEncoding, BoxFut, CloudApi, CloudArea, CloudNightVision,
    CloudOptionals, CloudSwitch, IR_SWITCH, PRIVACY, Packing, STATUS_LED, Session, TRACKING, pick,
};
use crate::errors::rpc_err;
use crate::session::Accounts;

/// Default siren auto-stop window (EZVIZ H8c manual alarm duration is ~60 s).
pub const SIREN_AUTO_STOP: Duration = Duration::from_secs(60);

/// The area write was not kept and the old area was written back.
const AREA_RESTORED: &str =
    "the camera did not keep the new detection area; the old one was restored";
/// The new area could not be read back, so the old one was written back to be safe.
const AREA_UNCONFIRMED_RESTORED: &str =
    "the new detection area could not be read back; the old one was restored";
/// The area write was not kept and writing the old area back failed too.
const AREA_RESTORE_FAILED: &str = "the camera did not keep the new area and restoring the old \
     one failed; check the area in the vendor app";
/// Human intelligent detection fallback switch type (`HUMAN_INTELLIGENT_DETECTION = 200`).
const HUMAN_DETECT_SWITCH: u32 = 200;

/// The switch types that carry `key`, in order of preference; `None` for keys driven by
/// other endpoints.
fn switch_kinds(key: SettingKey) -> Option<&'static [u32]> {
    match key {
        SettingKey::Privacy => Some(&PRIVACY),
        SettingKey::Tracking => Some(&TRACKING),
        SettingKey::AlarmLight => Some(&ALARM_LIGHT),
        SettingKey::StatusLed => Some(&STATUS_LED),
        _ => None,
    }
}

/// Runtime state per camera serial for command-driven keys.
#[derive(Clone, Copy, Debug, Default)]
struct Latched {
    /// When set and still in the future, the siren is considered sounding.
    siren_until: Option<Instant>,
    flipped: bool,
    /// The packed motion area layout a non-empty read confirmed for this camera. Kept in
    /// memory only: it is learned again from the next read after a restart.
    packing: Option<Packing>,
}

/// Settings handlers plus per-camera siren timer and flip fallback state.
#[derive(Debug)]
pub struct Controls {
    latched: Mutex<HashMap<String, Latched>>,
    siren_duration: Duration,
}

impl Default for Controls {
    fn default() -> Self {
        Self::with_siren_duration(SIREN_AUTO_STOP)
    }
}

/// `-32010` unless `caps` flags `key`; `-32602` unless `value` (when given) has the key's
/// type.
fn check(
    key: SettingKey,
    caps: &ControlCaps,
    value: Option<&SettingValue>,
) -> Result<(), RpcError> {
    if !key.supported_by(caps) {
        return Err(not_supported("setting"));
    }
    match value {
        Some(v) if v.value_type() != key.value_type() => {
            Err(invalid_params("value has the wrong type for this key"))
        }
        _ => Ok(()),
    }
}

/// Reads the camera's motion area.
async fn motion_area(accounts: &Accounts, serial: &str) -> Result<CloudArea, RpcError> {
    accounts
        .on_camera(serial, |api, s, serial| {
            Box::pin(async move { api.motion_area(&s, &serial).await })
        })
        .await
        .map_err(|e| rpc_err(&e))
}

/// The wire value for a cloud area; a grid the protocol cannot carry is a vendor error.
fn area_value(a: &CloudArea) -> Result<DetectionAreaValue, RpcError> {
    DetectionAreaValue::from_row_masks(AreaKind::Motion, a.height, a.width, &a.rows).ok_or_else(
        || {
            rpc_err(&ApiError::Protocol(
                "motion area does not fit the protocol".into(),
            ))
        },
    )
}

/// Whether `a` is a packed area whose layout is still a guess.
fn layout_unconfirmed(a: &CloudArea) -> bool {
    matches!(a.encoding, AreaEncoding::Packed(_)) && !a.packing_confirmed
}

fn area_result(a: &CloudArea, unverified: bool) -> Result<SettingResult, RpcError> {
    Ok(SettingResult {
        key: SettingKey::DetectionArea,
        value: SettingValue::Area(area_value(a)?),
        unverified,
    })
}

fn switch_result(key: SettingKey, on: bool) -> SettingResult {
    SettingResult {
        key,
        value: SettingValue::Switch(on),
        unverified: false,
    }
}

/// Canonical night vision mode from EZVIZ `NightVision_Model` + IR switch state.
fn night_vision_from_optionals(opt: &CloudOptionals, caps: &ControlCaps) -> String {
    if let Some(nv) = opt.night_vision {
        if nv.graphic_type == 0
            && caps.night_vision_modes.iter().any(|m| m == "off")
            && opt.switches.iter().any(|w| w.kind == IR_SWITCH && !w.on)
        {
            return "off".to_string();
        }
        return match nv.graphic_type {
            1 | 5 => "color".to_string(),
            2 => "smart".to_string(),
            _ => "ir".to_string(),
        };
    }
    if let Some(smart) = opt.smart_fill_light {
        return if smart { "smart" } else { "ir" }.to_string();
    }
    "ir".to_string()
}

/// Builds a sanitized `NightVision_Model` JSON payload following pyEzvizApi's rules.
fn night_vision_payload(current: Option<CloudNightVision>, graphic_type: u8) -> String {
    let cur = current.unwrap_or_default();
    let luminance = match graphic_type {
        1 => {
            if cur.luminance == 0 {
                0
            } else {
                cur.luminance.max(20)
            }
        }
        2 => {
            let base = if cur.luminance > 0 { cur.luminance } else { 40 };
            base.max(20)
        }
        _ => cur.luminance,
    };
    if graphic_type == 2 {
        let duration = cur.duration.clamp(15, 120);
        json!({
            "graphicType": graphic_type,
            "luminance": luminance,
            "duration": duration,
        })
        .to_string()
    } else {
        json!({
            "graphicType": graphic_type,
            "luminance": luminance,
        })
        .to_string()
    }
}

async fn rows(accounts: &Accounts, serial: &str) -> Result<Vec<CloudSwitch>, RpcError> {
    accounts
        .on_camera(serial, |api, s, serial| {
            Box::pin(async move { api.switches(&s, &serial).await })
        })
        .await
        .map_err(|e| rpc_err(&e))
}

async fn optionals(accounts: &Accounts, serial: &str) -> Result<CloudOptionals, RpcError> {
    accounts
        .on_camera(serial, |api, s, serial| {
            Box::pin(async move { api.optionals(&s, &serial).await })
        })
        .await
        .map_err(|e| rpc_err(&e))
}

impl Controls {
    /// Creates a handler whose siren state auto-expires after `siren_duration`.
    #[must_use]
    pub fn with_siren_duration(siren_duration: Duration) -> Self {
        Self {
            latched: Mutex::new(HashMap::new()),
            siren_duration,
        }
    }

    fn latched(&self, serial: &str) -> Latched {
        self.lock().get(serial).copied().unwrap_or_default()
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<String, Latched>> {
        lock(&self.latched)
    }

    /// Reads the motion area and keeps what is known about its packed layout. A non-empty read
    /// that one layout fits confirms it for this camera; a later read that confirms another
    /// layout replaces it. An area every layout reads alike (an empty one) is then taken in
    /// the confirmed layout instead of the first guess.
    async fn read_area(&self, accounts: &Accounts, serial: &str) -> Result<CloudArea, RpcError> {
        let mut area = motion_area(accounts, serial).await?;
        let AreaEncoding::Packed(read) = area.encoding else {
            return Ok(area);
        };
        let mut map = self.lock();
        let slot = map.entry(serial.to_string()).or_default();
        if area.packing_confirmed {
            if let Some(was) = slot.packing.filter(|p| *p != read) {
                crate::log::log(
                    "warn",
                    "the detection area layout differs from the confirmed one; using the new one",
                    json!({"was": was.name(), "now": read.name()}),
                );
            }
            slot.packing = Some(read);
        } else if let Some(known) = slot.packing
            && area.rows.iter().all(|r| *r == 0)
        {
            area.encoding = AreaEncoding::Packed(known);
            area.packing_confirmed = true;
        }
        Ok(area)
    }

    fn siren_active(&self, serial: &str, now: Instant) -> bool {
        let mut map = self.lock();
        let Some(slot) = map.get_mut(serial) else {
            return false;
        };
        match slot.siren_until {
            Some(until) if now < until => true,
            Some(_) => {
                slot.siren_until = None;
                false
            }
            None => false,
        }
    }

    /// Gets the first device group ID for a camera.
    /// This is a placeholder - in reality the group ID would come from the device list or
    /// a separate API call to get the user's device groups.
    async fn get_device_group_id(
        &self,
        _accounts: &Accounts,
        _serial: &str,
    ) -> Result<i64, RpcError> {
        // TODO: Get the actual group ID from the cloud API
        // For now, return a dummy value - the real implementation would query the group
        // The pyEzvizApi doesn't expose a direct "get groups for device" call,
        // but the groups are available in the device list response
        // We'll need to extend the device info to include group_id
        Ok(1) // Placeholder - this needs to be implemented
    }

    /// `settings.get`: reads real state from the cloud where available; siren expires
    /// automatically after [`Self::siren_duration`].
    pub async fn get(
        &self,
        accounts: &Accounts,
        serial: &str,
        caps: &ControlCaps,
        key: SettingKey,
    ) -> Result<SettingResult, RpcError> {
        check(key, caps, None)?;
        if let Some(kinds) = switch_kinds(key) {
            let on = pick(&rows(accounts, serial).await?, kinds).is_some_and(|w| w.on);
            return Ok(switch_result(key, on));
        }
        match key {
            SettingKey::Siren => Ok(switch_result(
                key,
                self.siren_active(serial, Instant::now()),
            )),
            SettingKey::ImageFlip => {
                if let Ok(opt) = optionals(accounts, serial).await
                    && let Some(real) = opt.image_flip_iot
                {
                    self.lock().entry(serial.to_string()).or_default().flipped = real;
                    return Ok(switch_result(key, real));
                }
                Ok(switch_result(key, self.latched(serial).flipped))
            }
            SettingKey::DetectionSensitivity => {
                let level = accounts
                    .on_camera(serial, |api, s, serial| {
                        Box::pin(async move { api.sensitivity(&s, &serial).await })
                    })
                    .await
                    .map_err(|e| rpc_err(&e))?;
                Ok(SettingResult {
                    key,
                    value: SettingValue::Level(u32::from(level)),
                    unverified: false,
                })
            }
            SettingKey::HumanDetection => {
                let opt = optionals(accounts, serial).await?;
                let on = match opt.human_detect_type {
                    Some(t) => t == 1,
                    None => opt
                        .switches
                        .iter()
                        .find(|w| w.kind == HUMAN_DETECT_SWITCH)
                        .is_some_and(|w| w.on),
                };
                Ok(switch_result(key, on))
            }
            SettingKey::VehicleDetection => {
                let opt = optionals(accounts, serial).await?;
                let on = opt
                    .vehicle_detect_type
                    .is_some_and(|t| t == 2 || (t > 0 && (t & 2) != 0));
                Ok(switch_result(key, on))
            }
            SettingKey::NightVision => {
                let opt = optionals(accounts, serial).await?;
                let mode = night_vision_from_optionals(&opt, caps);
                Ok(SettingResult {
                    key,
                    value: SettingValue::Mode(mode),
                    unverified: false,
                })
            }
            SettingKey::DetectionArea => {
                let area = self.read_area(accounts, serial).await?;
                area_result(&area, layout_unconfirmed(&area))
            }
            SettingKey::DefenceMode => {
                // Not readable from device-level APIs (group based), so it always reads Off.
                Ok(switch_result(key, false))
            }
            _ => Err(not_supported("setting")),
        }
    }

    /// `settings.set`; returns the value now in effect.
    ///
    /// The detection area is written fail-safe: the current area is read first and the
    /// new one must have its size; after the write it is read back, and on a mismatch the
    /// original is written back and an error is returned.
    pub async fn set(
        &self,
        accounts: &Accounts,
        serial: &str,
        caps: &ControlCaps,
        key: SettingKey,
        value: &SettingValue,
    ) -> Result<SettingResult, RpcError> {
        check(key, caps, Some(value))?;
        if let Some(kinds) = switch_kinds(key) {
            let &SettingValue::Switch(on) = value else {
                return Err(invalid_params("value has the wrong type for this key"));
            };
            let current = rows(accounts, serial).await?;
            let kind = pick(&current, kinds).map_or(kinds[0], |w| w.kind);
            self.call(accounts, serial, move |api, s, serial| {
                Box::pin(async move { api.set_switch(&s, &serial, kind, on).await })
            })
            .await?;
            return Ok(switch_result(key, on));
        }
        match (key, value) {
            (SettingKey::Siren, &SettingValue::Switch(on)) => {
                self.call(accounts, serial, move |api, s, serial| {
                    Box::pin(async move { api.siren(&s, &serial, on).await })
                })
                .await?;
                let until = on.then(|| Instant::now() + self.siren_duration);
                self.lock()
                    .entry(serial.to_string())
                    .or_default()
                    .siren_until = until;
                Ok(switch_result(key, on))
            }
            (SettingKey::ImageFlip, &SettingValue::Switch(on)) => {
                let iot = optionals(accounts, serial)
                    .await
                    .ok()
                    .and_then(|o| o.image_flip_iot);
                if iot.is_some() {
                    self.call(accounts, serial, move |api, s, serial| {
                        Box::pin(async move { api.set_image_flip_iot(&s, &serial, on).await })
                    })
                    .await?;
                    self.lock().entry(serial.to_string()).or_default().flipped = on;
                } else if self.latched(serial).flipped != on {
                    // Legacy mirror endpoint only toggles, so skip if already matching.
                    self.call(accounts, serial, |api, s, serial| {
                        Box::pin(async move { api.flip(&s, &serial).await })
                    })
                    .await?;
                    self.lock().entry(serial.to_string()).or_default().flipped = on;
                }
                Ok(switch_result(key, on))
            }
            (SettingKey::DetectionArea, SettingValue::Area(want)) => {
                self.set_area(accounts, serial, want).await
            }
            (SettingKey::DetectionSensitivity, &SettingValue::Level(level)) => {
                if !(1..=6).contains(&level) {
                    return Err(invalid_params("detectionSensitivity must be 1..=6"));
                }
                let lvl = level as u8;
                self.call(accounts, serial, move |api, s, serial| {
                    Box::pin(async move { api.set_sensitivity(&s, &serial, lvl).await })
                })
                .await?;
                Ok(SettingResult {
                    key,
                    value: SettingValue::Level(level),
                    unverified: false,
                })
            }
            (SettingKey::HumanDetection, &SettingValue::Switch(on)) => {
                let payload = if on { r#"{"type":1}"# } else { r#"{"type":3}"# };
                self.call(accounts, serial, move |api, s, serial| {
                    Box::pin(async move {
                        api.set_key_value(&s, &serial, "Alarm_DetectHumanCar", payload)
                            .await
                    })
                })
                .await?;
                Ok(switch_result(key, on))
            }
            (SettingKey::VehicleDetection, &SettingValue::Switch(on)) => {
                let payload = if on { r#"{"type":2}"# } else { r#"{"type":0}"# };
                self.call(accounts, serial, move |api, s, serial| {
                    Box::pin(async move {
                        api.set_key_value(&s, &serial, "Alarm_AdvancedDetect", payload)
                            .await
                    })
                })
                .await?;
                Ok(switch_result(key, on))
            }
            (SettingKey::NightVision, SettingValue::Mode(raw)) => {
                let mode = raw.trim().to_ascii_lowercase();
                if !caps.night_vision_modes.is_empty()
                    && !caps.night_vision_modes.iter().any(|m| m == &mode)
                {
                    return Err(invalid_params("night vision mode not supported by device"));
                }
                let opt = optionals(accounts, serial).await.unwrap_or_default();
                let uses_model = opt.night_vision.is_some()
                    || caps.night_vision_modes.iter().any(|m| m == "color");
                if uses_model {
                    let graphic_type = match mode.as_str() {
                        "ir" | "off" => 0,
                        "color" => 1,
                        "smart" => 2,
                        _ => return Err(invalid_params("unknown night vision mode")),
                    };
                    if caps.night_vision_modes.iter().any(|m| m == "off") {
                        let ir_on = mode != "off";
                        self.call(accounts, serial, move |api, s, serial| {
                            Box::pin(
                                async move { api.set_switch(&s, &serial, IR_SWITCH, ir_on).await },
                            )
                        })
                        .await?;
                    }
                    let payload = night_vision_payload(opt.night_vision, graphic_type);
                    self.call(accounts, serial, move |api, s, serial| {
                        let payload = payload.clone();
                        Box::pin(async move {
                            api.set_key_value(&s, &serial, "NightVision_Model", &payload)
                                .await
                        })
                    })
                    .await?;
                } else {
                    let enabled = match mode.as_str() {
                        "smart" => true,
                        "ir" => false,
                        _ => return Err(invalid_params("unknown smart fill light mode")),
                    };
                    self.call(accounts, serial, move |api, s, serial| {
                        Box::pin(
                            async move { api.set_smart_fill_light(&s, &serial, enabled).await },
                        )
                    })
                    .await?;
                }
                Ok(SettingResult {
                    key,
                    value: SettingValue::Mode(mode),
                    unverified: false,
                })
            }
            (SettingKey::DefenceMode, SettingValue::Mode(raw)) => {
                // Defence mode is set per device group via switchDefenceMode
                // The group ID needs to be resolved from the camera's device group
                // For now, use the first group the device belongs to
                let mode_str = raw.trim().to_ascii_lowercase();
                let mode_val = match mode_str.as_str() {
                    "off" => 0,
                    "away" => 1,
                    "home" => 2,
                    "sleep" => 2,
                    _ => return Err(invalid_params("unknown defence mode")),
                };
                // Get the first group ID for this device
                let group_id = self.get_device_group_id(accounts, serial).await?;
                self.call(accounts, serial, move |api, s, _serial| {
                    let gid = group_id;
                    let mode = mode_val;
                    Box::pin(async move { api.switch_defence_mode(&s, gid, mode).await })
                })
                .await?;
                Ok(SettingResult {
                    key,
                    value: SettingValue::Mode(mode_str),
                    unverified: false,
                })
            }
            _ => Err(not_supported("setting")),
        }
    }

    async fn set_area(
        &self,
        accounts: &Accounts,
        serial: &str,
        want: &DetectionAreaValue,
    ) -> Result<SettingResult, RpcError> {
        if want.kind != AreaKind::Motion {
            return Err(invalid_params("EZVIZ cameras only take a motion area"));
        }
        if !want.is_valid() {
            return Err(invalid_params("detectionArea size or cells are invalid"));
        }
        let before = self.read_area(accounts, serial).await?;
        if (want.rows, want.cols) != (before.height, before.width) {
            return Err(invalid_params(format!(
                "detectionArea must be {} rows by {} columns on this camera",
                before.height, before.width
            )));
        }
        let masks = want
            .to_row_masks()
            .ok_or_else(|| invalid_params("detectionArea is too wide"))?;
        // The write goes ahead with the layout that is only a guess; the owner decides from
        // the result whether the camera took it, and the log names the guess, never the cells.
        let unverified = layout_unconfirmed(&before);
        if let (true, AreaEncoding::Packed(guess)) = (unverified, before.encoding) {
            crate::log::log(
                "warn",
                "writing the detection area",
                json!({
                    "packing": "unconfirmed",
                    "guess": guess.name(),
                    "rows": before.height,
                    "cols": before.width,
                }),
            );
        }
        let area = motion_area_string(&masks, before.width, before.encoding);
        self.write_area(accounts, serial, area).await?;
        // The camera kept something else, or the re-read failed and nobody knows what it
        // kept: put the original back so nothing is half-applied. If that write fails too,
        // say so instead of claiming the old area is back. The old masks go back in the
        // same canonical form as every other write.
        let restored = match self.read_area(accounts, serial).await {
            Ok(after)
                if after.rows == masks
                    && after.width == before.width
                    && after.height == before.height =>
            {
                return area_result(&after, unverified);
            }
            Ok(after) => {
                if after.packing_confirmed && after.encoding != before.encoding {
                    // `read_area` already keeps the confirmed layout for the next write.
                    crate::log::log(
                        "warn",
                        "the camera reads the detection area in another layout than the one written",
                        json!({"packing": "confirmed"}),
                    );
                }
                AREA_RESTORED
            }
            Err(e) => {
                crate::log::log(
                    "warn",
                    "re-reading the detection area after a write failed",
                    json!({"error": e.message}),
                );
                AREA_UNCONFIRMED_RESTORED
            }
        };
        match self
            .write_area(
                accounts,
                serial,
                motion_area_string(&before.rows, before.width, before.encoding),
            )
            .await
        {
            Ok(()) => Err(rpc_err(&ApiError::Protocol(restored.into()))),
            Err(e) => {
                crate::log::log(
                    "warn",
                    "restoring the old detection area failed",
                    json!({"error": e.message}),
                );
                Err(rpc_err(&ApiError::Protocol(AREA_RESTORE_FAILED.into())))
            }
        }
    }

    async fn write_area(
        &self,
        accounts: &Accounts,
        serial: &str,
        area: String,
    ) -> Result<(), RpcError> {
        self.call(accounts, serial, move |api, s, serial| {
            let area = area.clone();
            Box::pin(async move { api.set_motion_area(&s, &serial, &area).await })
        })
        .await
    }

    async fn call<F>(&self, accounts: &Accounts, serial: &str, op: F) -> Result<(), RpcError>
    where
        F: Fn(Arc<dyn CloudApi>, Session, String) -> BoxFut<'static, Result<(), ApiError>>,
    {
        accounts
            .on_camera(serial, op)
            .await
            .map_err(|e| rpc_err(&e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unflagged_keys_and_wrong_types_are_refused() {
        let caps = ControlCaps {
            privacy: true,
            ..ControlCaps::default()
        };
        let e = check(SettingKey::Siren, &caps, None).unwrap_err();
        assert_eq!(e.code, camdeck_bridge::proto::codes::NOT_SUPPORTED);
        let e = check(SettingKey::Privacy, &caps, Some(&SettingValue::Level(1))).unwrap_err();
        assert_eq!(e.code, camdeck_bridge::proto::codes::INVALID_PARAMS);
        assert!(
            check(
                SettingKey::Privacy,
                &caps,
                Some(&SettingValue::Switch(true))
            )
            .is_ok()
        );
    }

    #[test]
    fn night_vision_payload_sanitizes_luminance_and_duration() {
        let smart: serde_json::Value = serde_json::from_str(&night_vision_payload(
            Some(CloudNightVision {
                graphic_type: 0,
                luminance: 0,
                duration: 5,
            }),
            2,
        ))
        .unwrap();
        assert_eq!(smart["graphicType"], 2);
        assert_eq!(smart["luminance"], 40);
        assert_eq!(smart["duration"], 15);

        let bw: serde_json::Value = serde_json::from_str(&night_vision_payload(None, 0)).unwrap();
        assert_eq!(bw["graphicType"], 0);
        assert!(bw.get("duration").is_none());
    }

    #[test]
    fn siren_state_expires_after_duration() {
        let controls = Controls::with_siren_duration(Duration::from_secs(30));
        let t0 = Instant::now();
        controls.lock().insert(
            "S1".into(),
            Latched {
                siren_until: Some(t0 + Duration::from_secs(30)),
                flipped: false,
                ..Latched::default()
            },
        );
        assert!(controls.siren_active("S1", t0 + Duration::from_secs(10)));
        assert!(!controls.siren_active("S1", t0 + Duration::from_secs(30)));
        assert!(!controls.siren_active("S1", t0 + Duration::from_secs(31)));
    }
}
