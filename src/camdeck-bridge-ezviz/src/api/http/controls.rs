//! Quick-control calls: switches (privacy, sleep, tracking, alarm light), the
//! siren and the picture flip. Request shapes follow pyezvizapi; see
//! `docs/recon/ezviz-quick-controls.md`.

use reqwest::Method;
use serde_json::Value;

use super::super::wire::{SwitchList, support_ext_has};
use super::{HttpApi, MAX_PAGES, valid_serial};
use crate::api::{ApiError, CloudControls, CloudSwitch, Session};

/// `supportExt` keys: siren (SupportAlarmVoice 7, SupportSiren 214).
const SIREN_KEYS: [&str; 2] = ["7", "214"];
/// `supportExt` key: alarm light (SupportAlarmLight 113).
const ALARM_LIGHT_KEYS: [&str; 1] = ["113"];
/// `supportExt` key: centre mirror, i.e. flip 180° (SupportMirrorCenter 37).
const FLIP_KEYS: [&str; 1] = ["37"];

/// `sendAlarm` form value that starts the siren.
const SIREN_ON: &str = "2";
/// `sendAlarm` form value that stops the siren.
const SIREN_OFF: &str = "1";

/// What one pagelist entry says about a camera's quick controls.
pub(super) fn from_page(
    support_ext: Option<&Value>,
    switches: Option<&SwitchList>,
) -> CloudControls {
    CloudControls {
        switches: switches.map(to_switches).unwrap_or_default(),
        siren: support_ext_has(support_ext, &SIREN_KEYS),
        alarm_light: support_ext_has(support_ext, &ALARM_LIGHT_KEYS),
        image_flip: support_ext_has(support_ext, &FLIP_KEYS),
    }
}

fn to_switches(list: &SwitchList) -> Vec<CloudSwitch> {
    list.states()
        .into_iter()
        .map(|(kind, on)| CloudSwitch { kind, on })
        .collect()
}

fn check_serial(serial: &str) -> Result<(), ApiError> {
    if valid_serial(serial) {
        Ok(())
    } else {
        Err(ApiError::Protocol("invalid device serial".into()))
    }
}

/// 2009 is "device not reachable" on the device calls.
fn device_call(result: Result<Value, ApiError>) -> Result<(), ApiError> {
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn support_ext_and_switch_rows_become_controls() {
        let list: SwitchList =
            serde_json::from_value(json!([{"type": 7, "enable": 1}, {"type": 303, "enable": 0}]))
                .unwrap();
        let c = from_page(Some(&json!({"214": "1", "37": "1"})), Some(&list));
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
        assert_eq!(from_page(None, None), CloudControls::default());
    }
}
