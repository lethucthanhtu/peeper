//! Device maintenance calls: `restartDevice`, `deviceSdcardStatus` and `deviceStorage`.
//! Shapes follow the Imou Open Platform docs (and pyimouapi); see
//! `docs/recon/device-maintenance.md`.

use camdeck_bridge::proto::methods::{StorageCard, StorageState};
use secrecy::ExposeSecret;
use serde_json::{Value, json};

use super::HttpApi;
use crate::api::{ApiError, Session};

impl HttpApi {
    /// `restartDevice {token, deviceId}`.
    pub(super) async fn reboot_impl(&self, s: &Session, serial: &str) -> Result<(), ApiError> {
        let url = self.resolve_url(&s.api_domain, "openapi/restartDevice")?;
        let params = json!({"token": s.access_token.expose_secret(), "deviceId": serial});
        let _: Value = self
            .post_endpoint(&url, &s.app_id, s.app_secret.expose_secret(), params)
            .await?;
        Ok(())
    }

    /// `deviceSdcardStatus`, then `deviceStorage` when the card is usable.
    pub(super) async fn storage_impl(
        &self,
        s: &Session,
        serial: &str,
    ) -> Result<Vec<StorageCard>, ApiError> {
        let token = s.access_token.expose_secret();
        let url = self.resolve_url(&s.api_domain, "openapi/deviceSdcardStatus")?;
        let status: Value = self
            .post_endpoint(
                &url,
                &s.app_id,
                s.app_secret.expose_secret(),
                json!({"token": token, "deviceId": serial}),
            )
            .await?;
        if !sd_status_readable(&status) {
            return Err(ApiError::Protocol(
                "deviceSdcardStatus returned no readable status".into(),
            ));
        }
        let state = parse_sd_state(&status);
        let (total_bytes, free_bytes) = if state == StorageState::Normal {
            let url = self.resolve_url(&s.api_domain, "openapi/deviceStorage")?;
            let sizes: Value = self
                .post_endpoint(
                    &url,
                    &s.app_id,
                    s.app_secret.expose_secret(),
                    json!({"token": token, "deviceId": serial}),
                )
                .await?;
            parse_sizes(&sizes)
        } else {
            (None, None)
        };
        Ok(vec![StorageCard {
            index: 0,
            name: None,
            state,
            total_bytes,
            free_bytes,
            format_progress: None,
        }])
    }
}

/// Whether `data.status` of `deviceSdcardStatus` is one of the documented values.
pub(crate) fn sd_status_readable(data: &Value) -> bool {
    matches!(
        data.get("status")
            .and_then(Value::as_str)
            .map(str::to_ascii_lowercase)
            .as_deref(),
        Some("normal" | "empty" | "recovering" | "abnormal")
    )
}

/// Maps `data.status` of `deviceSdcardStatus`.
pub(crate) fn parse_sd_state(data: &Value) -> StorageState {
    match data
        .get("status")
        .and_then(Value::as_str)
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("normal") => StorageState::Normal,
        Some("empty") => StorageState::Absent,
        Some("recovering") => StorageState::Formatting,
        _ => StorageState::Error,
    }
}

/// Reads `totalBytes` / `usedBytes` of `deviceStorage`; free = total - used.
pub(crate) fn parse_sizes(data: &Value) -> (Option<u64>, Option<u64>) {
    let num = |key: &str| {
        data.get(key).and_then(|v| {
            v.as_u64()
                .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
        })
    };
    let total = num("totalBytes");
    let free = match (total, num("usedBytes")) {
        (Some(t), Some(u)) => Some(t.saturating_sub(u)),
        _ => None,
    };
    (total, free)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sd_states_map() {
        assert_eq!(
            parse_sd_state(&json!({"status": "normal"})),
            StorageState::Normal
        );
        assert_eq!(
            parse_sd_state(&json!({"status": "empty"})),
            StorageState::Absent
        );
        assert_eq!(
            parse_sd_state(&json!({"status": "abnormal"})),
            StorageState::Error
        );
        assert_eq!(
            parse_sd_state(&json!({"status": "recovering"})),
            StorageState::Formatting
        );
        assert_eq!(parse_sd_state(&json!({})), StorageState::Error);
    }

    #[test]
    fn only_documented_statuses_are_readable() {
        for status in ["normal", "empty", "recovering", "abnormal", "NORMAL"] {
            assert!(sd_status_readable(&json!({"status": status})), "{status}");
        }
        assert!(!sd_status_readable(&json!({})));
        assert!(!sd_status_readable(&json!({"status": 3})));
        assert!(!sd_status_readable(&json!({"status": "weird"})));
    }

    #[test]
    fn sizes_parse_numbers_and_strings() {
        let (t, f) =
            parse_sizes(&json!({"totalBytes": 31_254_904_832_u64, "usedBytes": "27553759232"}));
        assert_eq!(t, Some(31_254_904_832));
        assert_eq!(f, Some(3_701_145_600));
        assert_eq!(parse_sizes(&json!({})), (None, None));
        assert_eq!(parse_sizes(&json!({"totalBytes": 10})), (Some(10), None));
    }
}
