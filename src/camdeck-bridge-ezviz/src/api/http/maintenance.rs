//! Device maintenance calls: reboot (`sysOper`) and storage status
//! (`queryStorageStatus`). Shapes follow pyezvizapi; the storage entry fields beyond
//! `index`/`name`/`status`/`formatRate` are unverified, see
//! `docs/recon/device-maintenance.md`.

use reqwest::Method;
use serde_json::Value;

use super::super::wire::value_as_i64;
use super::HttpApi;
use super::controls::{check_serial, device_call};
use crate::api::{ApiError, CloudStorage, CloudStorageState, Session};

/// `sysOper` operation code for a restart.
const OPER_REBOOT: &str = "1";
/// Storage capacity fields are reported in MiB (ISAPI convention; unverified).
const MIB: u64 = 1024 * 1024;

impl HttpApi {
    /// `POST /api/device/v2/sysOper/{serial}` with `oper=1`.
    pub(super) async fn reboot_impl(
        &self,
        session: &Session,
        serial: &str,
    ) -> Result<(), ApiError> {
        check_serial(serial)?;
        let host = Self::session_host(session)?;
        let path = format!("/api/device/v2/sysOper/{serial}");
        let rb = self
            .builder(
                Method::POST,
                &host,
                &path,
                &session.feature_code,
                Some(&session.session_id),
            )?
            .form(&[
                ("oper", OPER_REBOOT),
                ("deviceSerial", serial),
                ("delay", "1"),
            ]);
        device_call(self.authorised(rb).await)
    }

    /// `POST /api/device/queryStorageStatus` with `subSerial`.
    pub(super) async fn storage_impl(
        &self,
        session: &Session,
        serial: &str,
    ) -> Result<Vec<CloudStorage>, ApiError> {
        check_serial(serial)?;
        let host = Self::session_host(session)?;
        let rb = self
            .builder(
                Method::POST,
                &host,
                "/api/device/queryStorageStatus",
                &session.feature_code,
                Some(&session.session_id),
            )?
            .form(&[("subSerial", serial)]);
        match self.authorised(rb).await {
            Ok(body) => Ok(parse_storage(&body)),
            Err(ApiError::Vendor { code }) if code == "2009" => Err(ApiError::DeviceOffline),
            Err(e) => Err(e),
        }
    }
}

/// Reads the `storageStatus` list. A missing or empty list means no card.
pub(crate) fn parse_storage(body: &Value) -> Vec<CloudStorage> {
    let Some(list) = body.get("storageStatus").and_then(Value::as_array) else {
        return Vec::new();
    };
    list.iter()
        .enumerate()
        .filter_map(|(i, v)| parse_entry(i, v))
        .collect()
}

fn parse_entry(position: usize, v: &Value) -> Option<CloudStorage> {
    let obj = v.as_object()?;
    let int = |key: &str| obj.get(key).and_then(value_as_i64);
    let state = match int("status") {
        Some(0) => CloudStorageState::Normal,
        Some(2) => CloudStorageState::Unformatted,
        Some(3) => CloudStorageState::Formatting,
        _ => CloudStorageState::Error,
    };
    let mib = |keys: &[&str]| {
        keys.iter()
            .find_map(|k| int(k))
            .and_then(|n| u64::try_from(n).ok())
            .map(|n| n.saturating_mul(MIB))
    };
    let total_bytes = mib(&["capacity", "totalCapacity"]);
    let free_bytes = mib(&["freeSpace", "freeCapacity"]);
    let format_progress = (state == CloudStorageState::Formatting)
        .then(|| int("formatRate"))
        .flatten()
        .map(|p| u8::try_from(p.clamp(0, 100)).unwrap_or(0));
    Some(CloudStorage {
        index: int("index")
            .and_then(|n| u32::try_from(n).ok())
            .unwrap_or_else(|| u32::try_from(position).unwrap_or(u32::MAX)),
        name: obj
            .get("name")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
        state,
        total_bytes,
        free_bytes,
        format_progress,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn storage_states_and_sizes_parse() {
        let body = json!({"resultCode": "0", "storageStatus": [
            {"index": 0, "name": "SD", "status": 0, "capacity": 30000, "freeSpace": "1000"},
            {"index": "1", "status": 2},
            {"status": 3, "formatRate": 140},
            {"status": 9}
        ]});
        let cards = parse_storage(&body);
        assert_eq!(cards.len(), 4);
        assert_eq!(cards[0].state, CloudStorageState::Normal);
        assert_eq!(cards[0].total_bytes, Some(30000 * MIB));
        assert_eq!(cards[0].free_bytes, Some(1000 * MIB));
        assert_eq!(cards[0].name.as_deref(), Some("SD"));
        assert_eq!(cards[1].state, CloudStorageState::Unformatted);
        assert_eq!(cards[1].index, 1);
        assert_eq!(cards[2].state, CloudStorageState::Formatting);
        assert_eq!(cards[2].format_progress, Some(100));
        assert_eq!(cards[2].index, 2);
        assert_eq!(cards[3].state, CloudStorageState::Error);
    }

    #[test]
    fn missing_or_empty_list_is_no_card() {
        assert!(parse_storage(&json!({"resultCode": "0"})).is_empty());
        assert!(parse_storage(&json!({"resultCode": "0", "storageStatus": []})).is_empty());
        assert!(parse_storage(&json!({"storageStatus": [1, "x"]})).is_empty());
    }
}
