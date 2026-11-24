//! Quick controls behind `settings.get` / `settings.set` (bridge protocol §8.1): privacy,
//! auto tracking and the alarm light are cloud switches; the siren and the picture flip
//! are one-shot commands whose state the cloud never reports, so this module remembers
//! what it last sent. Vendor details: `docs/recon/ezviz-quick-controls.md`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use camdeck_bridge::proto::methods::{ControlCaps, SettingKey, SettingResult, SettingValue};
use camdeck_bridge_sdk::{RpcError, invalid_params, not_supported};

use crate::api::{ApiError, BoxFut, CloudApi, CloudControls, CloudSwitch, Session};
use crate::session::{Accounts, rpc_err};

/// Privacy switch types: 7 (privacy) first, 21 (sleep) on firmwares without it.
const PRIVACY: [u32; 2] = [7, 21];
/// Auto-tracking switch types: 650 first, 25 on older firmwares.
const TRACKING: [u32; 2] = [650, 25];
/// Alarm light switch type.
const ALARM_LIGHT: [u32; 1] = [303];

/// The switch types that carry `key`, in order of preference; `None` for the keys this
/// bridge drives with a command instead.
fn switch_kinds(key: SettingKey) -> Option<&'static [u32]> {
    match key {
        SettingKey::Privacy => Some(&PRIVACY),
        SettingKey::Tracking => Some(&TRACKING),
        SettingKey::AlarmLight => Some(&ALARM_LIGHT),
        _ => None,
    }
}

/// The row for the most preferred of `kinds` that the camera lists.
fn pick(rows: &[CloudSwitch], kinds: &[u32]) -> Option<CloudSwitch> {
    kinds
        .iter()
        .find_map(|k| rows.iter().find(|w| w.kind == *k).copied())
}

/// The v2 control flags for a camera: a switch flag only when the camera lists the
/// switch row; siren, flip and alarm light also when `supportExt` says so.
#[must_use]
pub fn caps(c: &CloudControls) -> ControlCaps {
    ControlCaps {
        privacy: pick(&c.switches, &PRIVACY).is_some(),
        tracking: pick(&c.switches, &TRACKING).is_some(),
        alarm_light: c.alarm_light || pick(&c.switches, &ALARM_LIGHT).is_some(),
        siren: c.siren,
        image_flip: c.image_flip,
        ..ControlCaps::default()
    }
}

/// What this bridge last sent for the command-driven keys of one camera.
#[derive(Clone, Copy, Debug, Default)]
struct Latched {
    siren: bool,
    flipped: bool,
}

/// Settings handlers plus the remembered siren and flip state per camera serial.
#[derive(Debug, Default)]
pub struct Controls {
    latched: Mutex<HashMap<String, Latched>>,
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

fn result(key: SettingKey, on: bool) -> SettingResult {
    SettingResult {
        key,
        value: SettingValue::Switch(on),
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

impl Controls {
    fn latched(&self, serial: &str) -> Latched {
        self.lock().get(serial).copied().unwrap_or_default()
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<String, Latched>> {
        self.latched.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `settings.get`: switches are read from the cloud; siren and flip report what this
    /// bridge last sent (off until then).
    pub async fn get(
        &self,
        accounts: &Accounts,
        serial: &str,
        caps: &ControlCaps,
        key: SettingKey,
    ) -> Result<SettingResult, RpcError> {
        check(key, caps, None)?;
        let on = match switch_kinds(key) {
            Some(kinds) => pick(&rows(accounts, serial).await?, kinds).is_some_and(|w| w.on),
            None => {
                let l = self.latched(serial);
                match key {
                    SettingKey::Siren => l.siren,
                    SettingKey::ImageFlip => l.flipped,
                    _ => return Err(not_supported("setting")),
                }
            }
        };
        Ok(result(key, on))
    }

    /// `settings.set`; returns the value now in effect.
    pub async fn set(
        &self,
        accounts: &Accounts,
        serial: &str,
        caps: &ControlCaps,
        key: SettingKey,
        value: &SettingValue,
    ) -> Result<SettingResult, RpcError> {
        check(key, caps, Some(value))?;
        let &SettingValue::Switch(on) = value else {
            return Err(invalid_params("value has the wrong type for this key"));
        };
        if let Some(kinds) = switch_kinds(key) {
            let current = rows(accounts, serial).await?;
            let kind = pick(&current, kinds).map_or(kinds[0], |w| w.kind);
            self.call(accounts, serial, move |api, s, serial| {
                Box::pin(async move { api.set_switch(&s, &serial, kind, on).await })
            })
            .await?;
            return Ok(result(key, on));
        }
        match key {
            SettingKey::Siren => {
                self.call(accounts, serial, move |api, s, serial| {
                    Box::pin(async move { api.siren(&s, &serial, on).await })
                })
                .await?;
                self.lock().entry(serial.to_string()).or_default().siren = on;
            }
            SettingKey::ImageFlip => {
                // The cloud only toggles, so a request for the state already in effect
                // sends nothing.
                if self.latched(serial).flipped != on {
                    self.call(accounts, serial, |api, s, serial| {
                        Box::pin(async move { api.flip(&s, &serial).await })
                    })
                    .await?;
                    self.lock().entry(serial.to_string()).or_default().flipped = on;
                }
            }
            _ => return Err(not_supported("setting")),
        }
        Ok(result(key, on))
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

    fn sw(kind: u32, on: bool) -> CloudSwitch {
        CloudSwitch { kind, on }
    }

    #[test]
    fn flags_follow_switch_rows_and_support_ext() {
        assert_eq!(caps(&CloudControls::default()), ControlCaps::default());
        let c = caps(&CloudControls {
            switches: vec![sw(21, false), sw(25, true)],
            siren: true,
            alarm_light: false,
            image_flip: false,
        });
        assert!(c.privacy && c.tracking && c.siren);
        assert!(!c.alarm_light && !c.image_flip && !c.night_vision);
        let c = caps(&CloudControls {
            switches: vec![sw(303, false)],
            ..CloudControls::default()
        });
        assert!(c.alarm_light && !c.privacy && !c.tracking);
    }

    #[test]
    fn the_preferred_switch_type_wins() {
        let rows = [sw(21, true), sw(7, false), sw(25, true)];
        assert_eq!(pick(&rows, &PRIVACY), Some(sw(7, false)));
        assert_eq!(pick(&rows, &TRACKING), Some(sw(25, true)));
        assert_eq!(pick(&rows, &ALARM_LIGHT), None);
    }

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
}
