//! [`KeyDirectory`] on Supabase: PostgREST reads of the account's own rows and RPC calls for
//! every write (the wire contract is in `docs/sync-backend.md`).
//!
//! Status mapping: 409 `Conflict`, 404 `NotFound`, 429 `Limited`; anything else that is not a
//! success, an answer that cannot be read, or a session that cannot be renewed is `Network`.

use std::sync::Arc;

use camdeck_sync::device::{DevicePublic, WrappedKeyring};
use camdeck_sync::keys::{
    ApprovalRequest, Commit, DeviceId, DeviceInfo, DirError, KeyDirectory, PairResponse,
};
use camdeck_sync::recovery::RecoveryRecipient;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::http::ApiRequest;
use super::session::Sessions;
use super::wire::{bytea, from_bytea, from_bytea_n};
use crate::sync_escrow::EscrowDirectory;
use zeroize::{Zeroize, Zeroizing};

/// The account's key directory on the sync backend.
pub struct SupabaseDirectory {
    sessions: Arc<Sessions>,
}

fn status_error(status: u16) -> DirError {
    match status {
        404 => DirError::NotFound,
        409 => DirError::Conflict,
        429 => DirError::Limited,
        _ => DirError::Network,
    }
}

/// Device ids on the server are UUIDs; anything else cannot exist there.
fn is_uuid(id: &DeviceId) -> bool {
    uuid::Uuid::try_parse(&id.0).is_ok()
}

#[derive(Deserialize)]
struct EpochRow {
    epoch: u64,
}

#[derive(Deserialize)]
struct DeviceRow {
    device_id: String,
    name: String,
    public_key: String,
}

#[derive(Deserialize)]
struct WrapRow {
    wrapped: String,
}

#[derive(Deserialize)]
struct RecoveryRow {
    recipient: String,
    wrapped: String,
}

#[derive(Deserialize)]
struct RequestRow {
    device_id: String,
    name: String,
    public_key: String,
    commitment: String,
    approver_id: Option<String>,
    approver_key: Option<String>,
    approver_nonce: Option<String>,
    revealed_nonce: Option<String>,
}

#[derive(Deserialize)]
struct EscrowRow {
    escrow_data: String,
    generation: i64,
}

impl Drop for EscrowRow {
    fn drop(&mut self) {
        self.escrow_data.zeroize();
    }
}

#[derive(Deserialize)]
struct KindRow {
    kind: String,
}

fn device(id: String, name: String, public_key: &str) -> Result<DeviceInfo, DirError> {
    Ok(DeviceInfo {
        id: DeviceId(id),
        name,
        public: DevicePublic(from_bytea_n::<32>(public_key).ok_or(DirError::Network)?),
    })
}

fn request(row: RequestRow) -> Result<ApprovalRequest, DirError> {
    let response = match (row.approver_id, row.approver_key, row.approver_nonce) {
        (Some(id), Some(key), Some(nonce)) => Some(PairResponse {
            approver: DeviceId(id),
            public: DevicePublic(from_bytea_n::<32>(&key).ok_or(DirError::Network)?),
            nonce: from_bytea_n::<16>(&nonce).ok_or(DirError::Network)?,
        }),
        (None, None, None) => None,
        _ => return Err(DirError::Network),
    };
    let reveal = match row.revealed_nonce {
        Some(n) => Some(from_bytea_n::<16>(&n).ok_or(DirError::Network)?),
        None => None,
    };
    Ok(ApprovalRequest {
        device: device(row.device_id, row.name, &row.public_key)?,
        commit: from_bytea_n::<32>(&row.commitment).ok_or(DirError::Network)?,
        response,
        reveal,
    })
}

impl SupabaseDirectory {
    pub fn new(sessions: Arc<Sessions>) -> SupabaseDirectory {
        SupabaseDirectory { sessions }
    }

    fn call(&self, req: &ApiRequest) -> Result<String, DirError> {
        let res = self.sessions.authed(req).map_err(|_| DirError::Network)?;
        if res.ok() {
            Ok(res.body)
        } else {
            Err(status_error(res.status))
        }
    }

    fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T, DirError> {
        let body = self.call(&ApiRequest::rest_get(path))?;
        serde_json::from_str(&body).map_err(|_| DirError::Network)
    }

    fn rpc(&self, name: &str, args: Value) -> Result<String, DirError> {
        self.call(&ApiRequest::rpc(name, args.to_string()))
    }

    /// The kinds of the account's live records, one entry per record. Only the kind is read:
    /// the records themselves are ciphertext.
    pub fn record_kinds(&self) -> Result<Vec<String>, DirError> {
        let rows: Vec<KindRow> = self.get("records?select=kind&deleted=eq.false")?;
        Ok(rows.into_iter().map(|r| r.kind).collect())
    }

    /// Sends `req`, which carries the escrowed code, and wipes our copy of its body afterwards.
    /// The answer is returned in a wiping buffer too. `Sessions::authed` clones the request
    /// internally for its retry, and that clone is not covered: the shared `http` types hold
    /// plain `String`s.
    fn secret_call(&self, mut req: ApiRequest) -> Result<Zeroizing<String>, DirError> {
        let sent = self.sessions.authed(&req);
        req.body.zeroize();
        let res = sent.map_err(|_| DirError::Network)?;
        let ok = res.ok();
        let status = res.status;
        let body = Zeroizing::new(res.body);
        if ok {
            Ok(body)
        } else {
            Err(status_error(status))
        }
    }
}

/// The `put_escrow` arguments, serialised straight into a wiping buffer.
#[derive(Serialize)]
struct PutEscrowArgs<'a> {
    escrow_data: &'a str,
    generation: u64,
}

impl EscrowDirectory for SupabaseDirectory {
    /// Stores the escrow row of the account (Easy mode): the recovery code, as sent.
    fn put_escrow(&self, data: &[u8], generation: u64) -> Result<(), DirError> {
        let hex = Zeroizing::new(bytea(data));
        let args = PutEscrowArgs {
            escrow_data: &hex,
            generation,
        };
        let body = Zeroizing::new(serde_json::to_string(&args).map_err(|_| DirError::Network)?);
        self.secret_call(ApiRequest::rpc("put_escrow", (*body).clone()))
            .map(drop)
    }

    /// The account's escrow row, if one exists.
    fn read_escrow(&self) -> Result<Option<(Vec<u8>, u64)>, DirError> {
        let body = self.secret_call(ApiRequest::rpc("read_escrow", "{}".into()))?;
        let rows: Vec<EscrowRow> = serde_json::from_str(&body).map_err(|_| DirError::Network)?;
        let Some(r) = rows.first() else {
            return Ok(None);
        };
        // Decode last: nothing can fail between here and the caller, who wipes the bytes.
        let generation = u64::try_from(r.generation).map_err(|_| DirError::Network)?;
        let data = from_bytea(&r.escrow_data).ok_or(DirError::Network)?;
        Ok(Some((data, generation)))
    }

    /// Removes the escrow row. Missing rows are not an error.
    fn delete_escrow(&self) -> Result<(), DirError> {
        self.rpc("delete_escrow", json!({})).map(drop)
    }

    /// Ends the account's other sessions, so a removed device cannot read the new code.
    fn sign_out_other_sessions(&self) -> Result<(), DirError> {
        self.sessions
            .sign_out_others()
            .map_err(|_| DirError::Network)
    }
}

impl KeyDirectory for SupabaseDirectory {
    fn epoch(&self) -> Result<u64, DirError> {
        let rows: Vec<EpochRow> = self.get("account_epoch?select=epoch")?;
        Ok(rows.first().map_or(0, |r| r.epoch))
    }

    fn devices(&self) -> Result<Vec<DeviceInfo>, DirError> {
        let rows: Vec<DeviceRow> =
            self.get("devices?select=device_id,name,public_key&order=created_at.asc")?;
        rows.into_iter()
            .map(|r| device(r.device_id, r.name, &r.public_key))
            .collect()
    }

    fn wrapped_for(&self, id: &DeviceId) -> Result<Option<WrappedKeyring>, DirError> {
        if !is_uuid(id) {
            return Ok(None);
        }
        let rows: Vec<WrapRow> = self.get(&format!(
            "wrapped_keyrings?select=wrapped&device_id=eq.{}",
            id.0
        ))?;
        match rows.first() {
            Some(r) => Ok(Some(WrappedKeyring(
                from_bytea(&r.wrapped).ok_or(DirError::Network)?,
            ))),
            None => Ok(None),
        }
    }

    fn recovery(&self) -> Result<Option<(RecoveryRecipient, WrappedKeyring)>, DirError> {
        let body = self.rpc("read_recovery", json!({}))?;
        let rows: Vec<RecoveryRow> = serde_json::from_str(&body).map_err(|_| DirError::Network)?;
        let Some(r) = rows.first() else {
            return Ok(None);
        };
        let recipient = from_bytea(&r.recipient)
            .and_then(|b| RecoveryRecipient::from_bytes(&b).ok())
            .ok_or(DirError::Network)?;
        let wrapped = from_bytea(&r.wrapped).ok_or(DirError::Network)?;
        Ok(Some((recipient, WrappedKeyring(wrapped))))
    }

    fn has_account_key(&self) -> Result<bool, DirError> {
        let body = self.rpc("has_account_key", json!({}))?;
        serde_json::from_str(&body).map_err(|_| DirError::Network)
    }

    fn commit(&self, expected: u64, c: Commit) -> Result<u64, DirError> {
        let add = c.add.map(
            |d| json!({ "device_id": d.id.0, "name": d.name, "public_key": bytea(&d.public.0) }),
        );
        let wraps: Vec<Value> = c
            .wraps
            .iter()
            .map(|(id, w)| json!({ "device_id": id.0, "wrapped": bytea(&w.0) }))
            .collect();
        let recovery = c
            .recovery
            .map(|(r, w)| json!({ "recipient": bytea(&r.to_bytes()), "wrapped": bytea(&w.0) }));
        let body = self.rpc(
            "commit",
            json!({
                "expected_epoch": expected,
                "add": add,
                "remove": c.remove.map(|id| id.0),
                "wraps": wraps,
                "recovery": recovery,
            }),
        )?;
        serde_json::from_str(&body).map_err(|_| DirError::Network)
    }

    fn request_approval(&self, d: DeviceInfo, commit: [u8; 32]) -> Result<(), DirError> {
        self.rpc(
            "request_approval",
            json!({
                "device_id": d.id.0,
                "name": d.name,
                "public_key": bytea(&d.public.0),
                "commitment": bytea(&commit),
            }),
        )
        .map(drop)
    }

    fn pending(&self) -> Result<Vec<ApprovalRequest>, DirError> {
        let rows: Vec<RequestRow> = self.get(
            "approval_requests?select=device_id,name,public_key,commitment,approver_id,\
             approver_key,approver_nonce,revealed_nonce&order=created_at.asc",
        )?;
        rows.into_iter().map(request).collect()
    }

    fn respond(&self, id: &DeviceId, r: PairResponse) -> Result<(), DirError> {
        self.rpc(
            "respond_pairing",
            json!({
                "device_id": id.0,
                "approver_id": r.approver.0,
                "approver_key": bytea(&r.public.0),
                "approver_nonce": bytea(&r.nonce),
            }),
        )
        .map(drop)
    }

    fn reveal(&self, id: &DeviceId, nonce: [u8; 16]) -> Result<(), DirError> {
        self.rpc(
            "reveal_pairing",
            json!({ "device_id": id.0, "nonce": bytea(&nonce) }),
        )
        .map(drop)
    }

    fn deny(&self, id: &DeviceId) -> Result<(), DirError> {
        self.rpc("deny_pairing", json!({ "device_id": id.0 }))
            .map(drop)
    }
}

/// The `MemoryDirectory` contract, run against the mock server through this client: what the
/// SQL functions must do is what the memory directory does (UUID device ids, as on the server).
#[cfg(test)]
mod tests {
    use super::*;
    use crate::cloud::auth;
    use crate::cloud::mock::MockSupabase;
    use crate::sync_escrow::EscrowMode;
    use crate::sync_flow::{Account, KeyOutcome, SyncKeys as _};
    use crate::sync_keys::{DirectoryKeys, SecretStoreKeys};
    use camdeck_core::secret::InMemorySecretStore;
    use camdeck_sync::device::DeviceSecret;
    use camdeck_sync::memory::{PAIRING_REQUESTS_PER_HOUR, PAIRING_TTL_SECS};
    use camdeck_sync::recovery::KdfParams;

    const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";

    fn signed_in(mock: &Arc<MockSupabase>) -> Arc<Sessions> {
        let s = Arc::new(Sessions::new(
            mock.clone(),
            Arc::new(InMemorySecretStore::new()),
        ));
        let code = mock.issue_code(VERIFIER);
        let t = auth::exchange(s.http(), &code, VERIFIER, s.now()).unwrap();
        s.begin(t).unwrap();
        s
    }

    fn setup() -> (Arc<MockSupabase>, SupabaseDirectory) {
        let mock = Arc::new(MockSupabase::new());
        let dir = SupabaseDirectory::new(signed_in(&mock));
        (mock, dir)
    }

    fn id() -> DeviceId {
        DeviceId(uuid::Uuid::new_v4().to_string())
    }

    fn info(id: &DeviceId) -> DeviceInfo {
        DeviceInfo {
            id: id.clone(),
            name: "desk".into(),
            public: DeviceSecret::generate().unwrap().public(),
        }
    }

    fn response() -> PairResponse {
        PairResponse {
            approver: id(),
            public: DeviceSecret::generate().unwrap().public(),
            nonce: [7; 16],
        }
    }

    #[test]
    fn commit_is_compare_and_swap_on_the_epoch() {
        let (mock, dir) = setup();
        assert_eq!(dir.epoch().unwrap(), 0);
        let add = Commit {
            add: Some(info(&id())),
            ..Commit::default()
        };
        assert_eq!(dir.commit(1, add.clone()).err(), Some(DirError::Conflict));
        assert!(dir.devices().unwrap().is_empty());
        assert_eq!(dir.commit(0, add.clone()).unwrap(), 1);
        assert_eq!(dir.commit(0, add.clone()).err(), Some(DirError::Conflict));
        mock.dir().bump_epoch_before_next_commit();
        assert_eq!(dir.commit(1, add).err(), Some(DirError::Conflict));
        assert_eq!(dir.epoch().unwrap(), 2);
    }

    #[test]
    fn commit_add_clears_pending_and_remove_deletes_wrap_or_is_not_found() {
        let (_, dir) = setup();
        let b = id();
        dir.request_approval(info(&b), [0; 32]).unwrap();
        let add = Commit {
            add: Some(info(&b)),
            wraps: vec![(b.clone(), WrappedKeyring(vec![1, 2, 3]))],
            ..Commit::default()
        };
        dir.commit(0, add.clone()).unwrap();
        dir.commit(1, add).unwrap();
        assert!(dir.pending().unwrap().is_empty());
        let devices = dir.devices().unwrap();
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].id, b);
        assert_eq!(dir.wrapped_for(&b).unwrap().unwrap().0, vec![1, 2, 3]);
        assert!(dir.has_account_key().unwrap());
        assert!(dir.recovery().unwrap().is_none());
        let remove = Commit {
            remove: Some(b.clone()),
            ..Commit::default()
        };
        dir.commit(2, remove.clone()).unwrap();
        assert!(dir.wrapped_for(&b).unwrap().is_none());
        assert!(!dir.has_account_key().unwrap());
        assert_eq!(dir.commit(3, remove).err(), Some(DirError::NotFound));
        assert_eq!(dir.epoch().unwrap(), 3);
        // An id the server could never hold is simply not there.
        assert!(dir.wrapped_for(&DeviceId("b".into())).unwrap().is_none());
    }

    #[test]
    fn the_recovery_wrap_round_trips_through_commit() {
        let (_, dir) = setup();
        let code = camdeck_sync::recovery::RecoveryCode::generate().unwrap();
        let (recipient, _) =
            camdeck_sync::recovery::recovery_setup(&code, 1, KdfParams::FLOOR).unwrap();
        let c = Commit {
            recovery: Some((recipient.clone(), WrappedKeyring(vec![9, 8]))),
            ..Commit::default()
        };
        dir.commit(0, c).unwrap();
        assert!(dir.has_account_key().unwrap());
        let (r, w) = dir.recovery().unwrap().unwrap();
        assert_eq!(r.to_bytes(), recipient.to_bytes());
        assert_eq!(w.0, vec![9, 8]);
    }

    #[test]
    fn pairing_requests_expire_after_the_ttl() {
        let (mock, dir) = setup();
        let b = id();
        dir.request_approval(info(&b), [3; 32]).unwrap();
        mock.dir().advance_clock(PAIRING_TTL_SECS - 1);
        let pending = dir.pending().unwrap();
        assert_eq!(pending.len(), 1);
        assert_eq!(
            (pending[0].device.id.clone(), pending[0].commit),
            (b.clone(), [3; 32])
        );
        mock.dir().advance_clock(1);
        assert!(dir.pending().unwrap().is_empty());
        assert_eq!(dir.respond(&b, response()).err(), Some(DirError::NotFound));
        assert_eq!(dir.reveal(&b, [1; 16]).err(), Some(DirError::NotFound));
        assert_eq!(dir.deny(&b).err(), Some(DirError::NotFound));
    }

    #[test]
    fn respond_and_reveal_are_single_use_and_ordered() {
        let (_, dir) = setup();
        let b = id();
        dir.request_approval(info(&b), [0; 32]).unwrap();
        assert_eq!(dir.reveal(&b, [1; 16]).err(), Some(DirError::Conflict));
        let r = response();
        dir.respond(&b, r.clone()).unwrap();
        assert_eq!(dir.respond(&b, response()).err(), Some(DirError::Conflict));
        dir.reveal(&b, [1; 16]).unwrap();
        assert_eq!(dir.reveal(&b, [2; 16]).err(), Some(DirError::Conflict));
        let p = &dir.pending().unwrap()[0];
        assert_eq!(p.reveal, Some([1; 16]));
        assert_eq!(p.response, Some(r));
    }

    #[test]
    fn pairing_requests_are_rate_limited_per_hour() {
        let (mock, dir) = setup();
        let b = id();
        for _ in 0..PAIRING_REQUESTS_PER_HOUR {
            dir.request_approval(info(&b), [0; 32]).unwrap();
        }
        assert_eq!(
            dir.request_approval(info(&b), [0; 32]).err(),
            Some(DirError::Limited)
        );
        mock.dir().advance_clock(3600);
        dir.request_approval(info(&b), [0; 32]).unwrap();
    }

    #[test]
    fn escrow_round_trips_and_generation() {
        let (_, dir) = setup();
        assert!(dir.read_escrow().unwrap().is_none());
        dir.put_escrow(&[1, 2, 3], 7).unwrap();
        assert_eq!(dir.read_escrow().unwrap(), Some((vec![1, 2, 3], 7)));
        dir.put_escrow(&[4], 8).unwrap();
        assert_eq!(dir.read_escrow().unwrap(), Some((vec![4], 8)));
        dir.delete_escrow().unwrap();
        assert!(dir.read_escrow().unwrap().is_none());
    }

    #[test]
    fn signing_out_other_sessions_keeps_this_one_and_cuts_the_escrow_off_for_the_rest() {
        let mock = Arc::new(MockSupabase::new());
        let mine = SupabaseDirectory::new(signed_in(&mock));
        let removed = SupabaseDirectory::new(signed_in(&mock));
        mine.put_escrow(&[9], 1).unwrap();
        assert!(removed.read_escrow().unwrap().is_some());

        mine.sign_out_other_sessions().unwrap();
        assert_eq!(mock.others_revoked(), 1);
        assert_eq!(removed.read_escrow().err(), Some(DirError::Network));
        assert_eq!(mine.read_escrow().unwrap(), Some((vec![9], 1)));
    }

    #[test]
    fn escrow_read_returns_none_when_empty() {
        let (_, dir) = setup();
        assert!(dir.read_escrow().unwrap().is_none());
    }

    #[test]
    fn deny_unknown_is_not_found() {
        let (_, dir) = setup();
        assert_eq!(dir.deny(&id()).err(), Some(DirError::NotFound));
    }

    #[test]
    fn refusals_and_outages_are_network_errors() {
        let (mock, dir) = setup();
        for status in [403, 500, 503] {
            mock.fail_next(status);
            assert_eq!(dir.devices().err(), Some(DirError::Network));
        }
        mock.offline_next();
        assert_eq!(dir.epoch().err(), Some(DirError::Network));
        // A 401 renews the session once and the call goes through.
        mock.expire_access();
        assert_eq!(dir.epoch().unwrap(), 0);
        assert_eq!(mock.refreshes(), 1);
        // With the session gone for good, nothing is read.
        mock.revoke_refresh();
        mock.expire_access();
        assert_eq!(dir.epoch().err(), Some(DirError::Network));
    }

    #[test]
    fn record_kinds_reads_only_the_kinds() {
        let (mock, dir) = setup();
        assert!(dir.record_kinds().unwrap().is_empty());
        mock.set_records(&["camera", "prefs"]);
        assert_eq!(dir.record_kinds().unwrap(), vec!["camera", "prefs"]);
        assert!(
            mock.log()
                .iter()
                .any(|l| l == "GET /rest/v1/records?select=kind&deleted=eq.false")
        );
    }

    fn account() -> Account {
        Account {
            email: MockSupabase::EMAIL.into(),
        }
    }

    fn keys(mock: &Arc<MockSupabase>) -> DirectoryKeys {
        DirectoryKeys::new(
            Arc::new(SupabaseDirectory::new(signed_in(mock))),
            Arc::new(SecretStoreKeys::new(Arc::new(InMemorySecretStore::new()))),
            "desk".into(),
            KdfParams::FLOOR,
        )
    }

    /// Like [`keys`], with the Supabase escrow RPCs behind it (Easy mode).
    fn keys_with_escrow(mock: &Arc<MockSupabase>) -> DirectoryKeys {
        keys(mock).with_escrow(Arc::new(SupabaseDirectory::new(signed_in(mock))))
    }

    #[test]
    fn key_setup_runs_end_to_end_over_the_backend() {
        let mock = Arc::new(MockSupabase::new());
        let first = keys(&mock);
        assert!(matches!(
            first.prepare(&account()).unwrap(),
            KeyOutcome::NewRecovery(_)
        ));
        assert!(matches!(
            first.prepare(&account()).unwrap(),
            KeyOutcome::Ready
        ));
        // A second PC on the same account has to be approved by the first.
        let second = keys(&mock);
        assert!(matches!(
            second.prepare(&account()).unwrap(),
            KeyOutcome::AwaitingApproval { code: None, .. }
        ));
        assert_eq!(first.view(&account()).unwrap().pending.len(), 1);
    }

    #[test]
    fn a_second_pc_signs_in_in_one_step_through_the_escrow_rpcs() {
        let mock = Arc::new(MockSupabase::new());
        let first = keys_with_escrow(&mock);
        assert!(matches!(
            first.prepare_first(&account(), EscrowMode::Easy).unwrap(),
            KeyOutcome::NewRecovery(_)
        ));
        let second = keys_with_escrow(&mock);
        assert_eq!(second.prepare(&account()).unwrap(), KeyOutcome::Ready);
        assert!(first.view(&account()).unwrap().pending.is_empty());
        assert_eq!(first.view(&account()).unwrap().devices.len(), 2);
    }
}
