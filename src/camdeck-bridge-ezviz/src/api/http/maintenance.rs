//! Device maintenance calls: reboot (`sysOper`) and storage status
//! (`queryStorageStatus`). Shapes follow pyezvizapi; the storage entry fields beyond
//! `index`/`name`/`status`/`formatRate` are unverified, see
//! `docs/recon/device-maintenance.md`.

use reqwest::Method;
use serde_json::Value;

use super::super::wire::{describe_shape, value_as_i64};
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
        let reply = match self.read_reply(rb, "storage").await {
            Ok(reply) => reply,
            Err(ApiError::Vendor { code }) if code == "2009" => {
                return Err(ApiError::DeviceOffline);
            }
            Err(e) => return Err(e),
        };
        crate::log::log(
            "info",
            "storage reply",
            serde_json::json!({"shape": describe_shape(&reply.body)}),
        );
        let cards = parse_storage(&reply.body);
        if cards.is_ok() {
            crate::log::log(
                "info",
                "storage cards",
                serde_json::json!({"cards": state_codes(&reply.body)}),
            );
        }
        cards
    }
}

/// Reads the `storageStatus` list: an array, an object or a string holding either. The
/// real H8c reply is an object whose `storageList` holds the cards. An explicit empty
/// array means no card. A missing list, a type that is none of those, or a list without
/// one readable card is [`ApiError::Protocol`]: the card state is unknown. Entries with
/// status `-1` (storage not supported) and non-objects are not cards.
pub(crate) fn parse_storage(body: &Value) -> Result<Vec<CloudStorage>, ApiError> {
    let unknown = || ApiError::Protocol("storage list missing or unreadable".into());
    let entries = storage_entries(body).ok_or_else(unknown)?;
    if entries.is_empty() {
        return Ok(Vec::new());
    }
    let cards: Vec<CloudStorage> = entries
        .iter()
        .enumerate()
        .filter_map(|(position, entry)| parse_entry(position, entry))
        .collect();
    if cards.is_empty() {
        return Err(unknown());
    }
    Ok(cards)
}

fn storage_entries(body: &Value) -> Option<Vec<Value>> {
    let list = decode_json_list(body.get("storageStatus")?)?;
    Some(match list {
        Value::Array(items) => items,
        Value::Object(mut map) if map.contains_key("storageList") => {
            match decode_json_list(&map.remove("storageList")?)? {
                Value::Array(items) => items,
                Value::Object(entry) if !entry.is_empty() => vec![Value::Object(entry)],
                _ => return None,
            }
        }
        Value::Object(map) if map.contains_key("status") => vec![Value::Object(map)],
        Value::Object(map) if !map.is_empty() => map.into_iter().map(|(_, entry)| entry).collect(),
        _ => return None,
    })
}

/// The integer state codes of each card (`status`, `hdStatus`, `type`): numbers only, so
/// the log can settle what the codes mean without leaking anything.
fn state_codes(body: &Value) -> Vec<Value> {
    storage_entries(body)
        .unwrap_or_default()
        .iter()
        .filter_map(Value::as_object)
        .map(|entry| {
            let code = |key: &str| entry.get(key).and_then(value_as_i64);
            serde_json::json!({
                "status": code("status"),
                "hdStatus": code("hdStatus"),
                "type": code("type"),
                "healthLevel": code("healthLevel"),
            })
        })
        .collect()
}

fn decode_json_list(v: &Value) -> Option<Value> {
    match v {
        Value::Array(_) => Some(v.clone()),
        Value::Object(_) => Some(v.clone()),
        Value::String(text) => match serde_json::from_str::<Value>(text).ok()? {
            list @ (Value::Array(_) | Value::Object(_)) => Some(list),
            _ => None,
        },
        _ => None,
    }
}

fn parse_entry(position: usize, v: &Value) -> Option<CloudStorage> {
    let obj = v.as_object()?;
    let int = |key: &str| obj.get(key).and_then(value_as_i64);
    let state = match int("status") {
        Some(-1) => return None,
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
        let cards = parse_storage(&body).unwrap();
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
        let empty = parse_storage(&json!({"resultCode": "0", "storageStatus": []}));
        assert!(empty.expect("explicit empty list").is_empty());
        let empty = parse_storage(&json!({"resultCode": "0", "storageStatus": "[]"}));
        assert!(empty.expect("string-encoded empty list").is_empty());
    }

    #[test]
    fn storage_missing_list_is_unknown_not_empty() {
        for body in [
            json!({"resultCode": "0"}),
            json!({"resultCode": "0", "storageStatus": null}),
            json!({"resultCode": "0", "storageStatus": 7}),
            json!({"resultCode": "0", "storageStatus": "not json"}),
            json!({"resultCode": "0", "storageStatus": "3"}),
            json!({"storageStatus": [1, "x"]}),
        ] {
            let err = parse_storage(&body).expect_err("unknown");
            assert!(matches!(err, ApiError::Protocol(_)), "{body}: {err:?}");
        }
    }

    #[test]
    fn storage_array_object_and_string_forms_parse() {
        let entry = json!({"index": 1, "status": 0, "capacity": "29808", "freeSpace": "3530"});
        let forms = [
            json!({"storageStatus": [entry.clone()]}),
            json!({"storageStatus": entry.clone()}),
            json!({"storageStatus": {"0": entry.clone()}}),
            json!({"storageStatus": json!([entry.clone()]).to_string()}),
            json!({"storageStatus": entry.to_string()}),
        ];
        for body in forms {
            let cards = parse_storage(&body).expect("readable");
            assert_eq!(cards.len(), 1, "{body}");
            assert_eq!(cards[0].index, 1);
            assert_eq!(cards[0].state, CloudStorageState::Normal);
            assert_eq!(cards[0].total_bytes, Some(29_808 * MIB));
            assert_eq!(cards[0].free_bytes, Some(3_530 * MIB));
        }
        let mixed = parse_storage(&json!({"storageStatus": [1, {"status": 1}]})).unwrap();
        assert_eq!(mixed.len(), 1);
        assert_eq!(mixed[0].state, CloudStorageState::Error);
    }

    #[test]
    fn storage_status_minus_one_is_unsupported() {
        let err = parse_storage(&json!({"storageStatus": [{"index": 1, "status": -1}]}))
            .expect_err("unsupported is unknown");
        assert!(matches!(err, ApiError::Protocol(_)), "{err:?}");
        let cards = parse_storage(&json!({"storageStatus": [
            {"status": -1}, {"status": 1}
        ]}))
        .unwrap();
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].state, CloudStorageState::Error);
    }

    #[test]
    fn storage_nested_storage_list_reads_the_card() {
        let body: Value =
            serde_json::from_str(include_str!("../../../fixtures/storage-nested-masked.json"))
                .unwrap();
        assert!(body["storageStatus"]["storageList"].is_array());
        let cards = parse_storage(&body).expect("the card inside storageList is read");
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].index, 1);
        assert_eq!(cards[0].state, CloudStorageState::Normal);
        assert_eq!(cards[0].total_bytes, Some(29_808 * MIB));
    }

    #[test]
    fn storage_nested_list_forms_and_empty() {
        let entry = json!({"index": 1, "status": 0, "capacity": 100});
        let forms = [
            json!({"storageStatus": {"result": "0", "storageList": [entry.clone()]}}),
            json!({"storageStatus": {"storageList": entry.clone()}}),
            json!({"storageStatus": {"storageList": json!([entry.clone()]).to_string()}}),
            json!({"storageStatus": json!({"storageList": [entry.clone()]}).to_string()}),
        ];
        for body in forms {
            let cards = parse_storage(&body).expect("readable");
            assert_eq!(cards.len(), 1, "{body}");
            assert_eq!(cards[0].state, CloudStorageState::Normal);
        }
        for empty in [
            json!({"storageStatus": {"storageList": []}}),
            json!({"storageStatus": {"formatingRate": "-1", "storageList": "[]"}}),
        ] {
            assert!(parse_storage(&empty).expect("explicit empty").is_empty());
        }
        let err = parse_storage(&json!({"storageStatus": {"result": "0"}})).unwrap_err();
        assert!(matches!(err, ApiError::Protocol(_)), "{err:?}");
    }

    #[test]
    fn a_listed_card_is_never_dropped_for_an_unknown_state_code() {
        let body = json!({"storageStatus": {"storageList": [
            {"index": 1, "status": 7, "hdStatus": 0, "capacity": 100}
        ]}});
        let cards = parse_storage(&body).expect("a listed card is a card");
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].state, CloudStorageState::Error);
    }

    #[test]
    fn storage_list_edge_cases_are_unknown_or_listed_cards() {
        for unreadable in [
            json!({"storageStatus": {}}),
            json!({"storageStatus": "{}"}),
            json!({"storageStatus": {"storageList": {}}}),
            json!({"storageStatus": {"storageList": null}}),
            json!({"storageStatus": {"storageList": ""}}),
        ] {
            let err = parse_storage(&unreadable).unwrap_err();
            assert!(
                matches!(err, ApiError::Protocol(_)),
                "{unreadable}: {err:?}"
            );
        }
        let both =
            json!({"storageStatus": {"status": 5, "storageList": [{"index": 1, "status": 0}]}});
        let cards = parse_storage(&both).unwrap();
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].state, CloudStorageState::Normal);
    }
}
