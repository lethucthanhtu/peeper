//! Scenario g: a cloud bridge sign-in (ADR-0083) travels sealed from device A to device B of the
//! same account; only the allowed fields arrive, and another user reads none of it.
//! Fake values only. Failure messages name the step, never a value.

use std::collections::BTreeMap;
use std::sync::Arc;

use camdeck_sync::{Keyring, RecordKind};

use super::device::Device;
use super::stack::{PlainHttp, User};
use super::{Step, ensure};
use crate::cloud::records::RecordTransport;
use crate::record_sync::bridge_login::BridgeLoginPayload;
use crate::record_sync::secret::SecretValue;

const BRIDGE: &str = "ezviz";
const ACCOUNT: &str = "ezv-live-test";
/// The fields A typed, plus one a sign-in must never carry.
const TYPED: &[(&str, &str)] = &[
    ("account", "fake-user"),
    ("password", "FAKE-PASSWORD"),
    ("region", "eu"),
    ("sessionId", "FAKE-SESSION"),
];
const SYNCED: &[&str] = &["account", "password", "region"];

fn typed_fields() -> Step<BTreeMap<String, SecretValue>> {
    TYPED
        .iter()
        .map(|(name, value)| {
            let v = SecretValue::new(value).ok_or("a fake value did not fit")?;
            Ok(((*name).to_owned(), v))
        })
        .collect()
}

/// Whether `got` holds exactly the synced fields with the values A typed.
fn same_synced(got: &BTreeMap<String, SecretValue>) -> bool {
    let names: Vec<&str> = got.keys().map(String::as_str).collect();
    names == SYNCED
        && SYNCED.iter().all(|name| {
            let typed = TYPED.iter().find(|(n, _)| n == name).map(|(_, v)| *v);
            got.get(*name).map(SecretValue::expose) == typed
        })
}

/// Runs scenario g with A and B already holding the account keyring.
pub fn scenario(
    http: &Arc<PlainHttp>,
    a: &mut Device,
    ring_a: &Keyring,
    b: &mut Device,
    ring_b: &Keyring,
) -> Step<()> {
    // A's own encoder keeps only the allowed fields.
    let built = BridgeLoginPayload::of(BRIDGE, ACCOUNT, "Fake account", "c2FsdA", typed_fields()?);
    ensure(
        same_synced(&built.fields),
        "encode kept a field off the list",
    )?;
    let clean = built.encode();

    // A writer that ignores the list: the pulling side must still drop the extra field.
    let mut raw: serde_json::Value =
        serde_json::from_slice(&clean).map_err(|_| "encoded payload is not JSON")?;
    raw["fields"]["sessionId"] = serde_json::Value::from("FAKE-SESSION");
    let tampered = serde_json::to_vec(&raw).map_err(|_| "could not build the raw payload")?;

    let ids = [
        uuid::Uuid::new_v4().to_string(),
        uuid::Uuid::new_v4().to_string(),
    ];
    for (id, bytes) in ids.iter().zip([&clean, &tampered]) {
        let (_, stored) = a.write_kind(RecordKind::Secret, ring_a, id, Some(bytes))?;
        ensure(stored == 1, "a sign-in record was not stored")?;
    }

    // The fresh account holds no other secret rows, so B pulls them all and finds both by id.
    let got = b.pull_kind(RecordKind::Secret, ring_b, None)?;
    ensure(
        got.unreadable.is_empty(),
        "B could not open a sign-in record",
    )?;
    for id in &ids {
        let row = got
            .rows
            .iter()
            .find(|r| r.record_id == *id)
            .ok_or("B did not pull a sign-in record")?;
        let login = (row.payload.as_deref())
            .and_then(BridgeLoginPayload::decode)
            .ok_or("B could not decode a sign-in")?;
        ensure(
            login.local_id() == built.local_id(),
            "B decoded another sign-in",
        )?;
        ensure(
            same_synced(&login.fields),
            "B got fields other than A typed",
        )?;
    }

    // Another user reads none of it.
    let other = Device::new(http, User::random().sign_up(http)?)?;
    let listed = other
        .records
        .list(None)
        .map_err(|e| format!("list: {e:?}"))?;
    ensure(listed.is_empty(), "another user listed a sign-in")?;
    ensure(
        other.records.fetch(&ids).is_ok_and(|rows| rows.is_empty()),
        "another user fetched a sign-in",
    )
}
