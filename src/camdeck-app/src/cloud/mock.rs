//! An in-process stand-in for the Supabase project, for tests only: GoTrue's PKCE exchange,
//! refresh and logout, and the PostgREST/RPC contract of `docs/sync-backend.md` over a
//! [`MemoryDirectory`]. No socket is opened; it answers [`ApiRequest`]s directly.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use camdeck_core::sync::lock;
use camdeck_sync::device::{DevicePublic, WrappedKeyring};
use camdeck_sync::keys::{Commit, DeviceId, DeviceInfo, DirError, KeyDirectory, PairResponse};
use camdeck_sync::memory::MemoryDirectory;
use camdeck_sync::records::Row;
use camdeck_sync::recovery::RecoveryRecipient;
use serde_json::{Value, json};

use super::http::{ApiHttp, ApiRequest, ApiResponse, DB_SCHEMA, Method, NetError};
use super::mock_records::RecordStore;
use super::pkce::challenge_of;
use super::wire::{bytea, from_bytea, from_bytea_n, parse_query, single};

#[derive(Default)]
struct State {
    next: u64,
    /// Auth code → the S256 challenge it was issued for and the account it signs in.
    codes: HashMap<String, (String, String)>,
    refresh: HashSet<String>,
    /// Refresh token → the account of that session.
    owners: HashMap<String, String>,
    /// Access token → the refresh token of the same session.
    access: HashMap<String, String>,
    refreshes: usize,
    logouts: usize,
    /// Sessions ended by `scope=others` calls.
    others_revoked: usize,
    fail_next: Option<u16>,
    offline_next: bool,
    records: RecordStore,
    /// Account → its escrow row: the bytes and the recovery generation they belong to.
    escrow: HashMap<String, (Vec<u8>, i64)>,
    /// Server clock (ms since the epoch) for the stamp check; the system clock when unset.
    now_ms: Option<u64>,
    log: Vec<String>,
}

pub struct MockSupabase {
    state: Mutex<State>,
    dir: MemoryDirectory,
}

fn answer(status: u16, body: Value) -> ApiResponse {
    ApiResponse {
        status,
        body: body.to_string(),
    }
}

fn dir_status(e: DirError) -> u16 {
    match e {
        DirError::NotFound => 404,
        DirError::Conflict => 409,
        DirError::Limited => 429,
        DirError::Network => 503,
    }
}

fn done<T>(r: Result<T, DirError>, ok: impl FnOnce(T) -> Value) -> ApiResponse {
    match r {
        Ok(v) => answer(200, ok(v)),
        Err(e) => answer(dir_status(e), json!({ "message": "error" })),
    }
}

/// PostgREST's answer to a request for a schema it does not serve. Without a profile header
/// a real project would fall back to its default schema, where Peeper's tables do not exist.
fn wrong_schema() -> ApiResponse {
    answer(
        406,
        json!({ "code": "PGRST106", "message": "The schema must be one of the following: peeper" }),
    )
}

/// Whether `req` names [`DB_SCHEMA`] with the profile header its method needs, and only that one.
fn names_schema(req: &ApiRequest) -> bool {
    let (wanted, other) = match req.method {
        Method::Get => ("Accept-Profile", "Content-Profile"),
        Method::Post => ("Content-Profile", "Accept-Profile"),
    };
    req.header(wanted) == Some(DB_SCHEMA) && req.header(other).is_none()
}

fn has_profile(req: &ApiRequest) -> bool {
    req.header("Accept-Profile").is_some() || req.header("Content-Profile").is_some()
}

fn system_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

fn bad() -> ApiResponse {
    answer(400, json!({ "message": "bad request" }))
}

fn uuid_of(v: &Value) -> Option<DeviceId> {
    let s = v.as_str()?;
    uuid::Uuid::try_parse(s).ok()?;
    Some(DeviceId(s.to_owned()))
}

fn bytes_n<const N: usize>(v: &Value) -> Option<[u8; N]> {
    from_bytea_n::<N>(v.as_str()?)
}

fn info_of(v: &Value) -> Option<DeviceInfo> {
    Some(DeviceInfo {
        id: uuid_of(&v["device_id"])?,
        name: v["name"].as_str()?.to_owned(),
        public: DevicePublic(bytes_n::<32>(&v["public_key"])?),
    })
}

fn commit_of(v: &Value) -> Option<(u64, Commit)> {
    let expected = v["expected_epoch"].as_u64()?;
    let add = match &v["add"] {
        Value::Null => None,
        a => Some(info_of(a)?),
    };
    let remove = match &v["remove"] {
        Value::Null => None,
        r => Some(uuid_of(r)?),
    };
    let mut wraps = Vec::new();
    for w in v["wraps"].as_array()? {
        wraps.push((
            uuid_of(&w["device_id"])?,
            WrappedKeyring(from_bytea(w["wrapped"].as_str()?)?),
        ));
    }
    let recovery = match &v["recovery"] {
        Value::Null => None,
        r => Some((
            RecoveryRecipient::from_bytes(&from_bytea(r["recipient"].as_str()?)?).ok()?,
            WrappedKeyring(from_bytea(r["wrapped"].as_str()?)?),
        )),
    };
    Some((
        expected,
        Commit {
            add,
            remove,
            wraps,
            recovery,
        },
    ))
}

impl MockSupabase {
    pub const EMAIL: &'static str = "someone@example.com";
    /// The account [`MockSupabase::issue_code`] signs in.
    pub const USER: &'static str = "8d0e6a57-2c55-4b1d-9a3a-6f1b2a9c0e11";

    pub fn new() -> MockSupabase {
        MockSupabase {
            state: Mutex::new(State::default()),
            dir: MemoryDirectory::new(),
        }
    }

    /// The directory behind the REST endpoints, for clock and fault hooks.
    pub fn dir(&self) -> &MemoryDirectory {
        &self.dir
    }

    fn token(s: &mut State, kind: &str) -> String {
        s.next += 1;
        format!("{kind}-{}", s.next)
    }

    /// An auth code for the sign-in that holds `verifier`, as Google and Supabase would send
    /// to the redirect.
    pub fn issue_code(&self, verifier: &str) -> String {
        self.issue_code_for_challenge(&challenge_of(verifier))
    }

    /// An auth code bound to an S256 `challenge`.
    pub fn issue_code_for_challenge(&self, challenge: &str) -> String {
        self.issue_code_as(challenge, Self::USER)
    }

    /// An auth code bound to an S256 `challenge` that signs in account `user`.
    pub fn issue_code_as(&self, challenge: &str, user: &str) -> String {
        let mut s = lock(&self.state);
        let code = Self::token(&mut s, "code");
        s.codes
            .insert(code.clone(), (challenge.to_owned(), user.to_owned()));
        code
    }

    pub fn refreshes(&self) -> usize {
        lock(&self.state).refreshes
    }

    pub fn logouts(&self) -> usize {
        lock(&self.state).logouts
    }

    /// How many other sessions `scope=others` calls have ended.
    pub fn others_revoked(&self) -> usize {
        lock(&self.state).others_revoked
    }

    /// Every access token stops working (as if it expired early).
    pub fn expire_access(&self) {
        lock(&self.state).access.clear();
    }

    /// Every refresh token stops working (revoked elsewhere).
    pub fn revoke_refresh(&self) {
        lock(&self.state).refresh.clear();
    }

    /// The next request gets `status` and an empty object.
    pub fn fail_next(&self, status: u16) {
        lock(&self.state).fail_next = Some(status);
    }

    /// The next request gets no answer at all.
    pub fn offline_next(&self) {
        lock(&self.state).offline_next = true;
    }

    /// Gives [`Self::USER`] one live record of each kind (envelopes are junk).
    pub fn set_records(&self, kinds: &[&str]) {
        let mut s = lock(&self.state);
        for (n, kind) in kinds.iter().enumerate() {
            let row = Row {
                record_id: format!("00000000-0000-4000-8000-{n:012}"),
                kind: (*kind).to_owned(),
                hlc: format!("{:013}-000000-{}", 1, Self::USER),
                deleted: false,
                envelope: Some(vec![0; 8]),
            };
            s.records.insert(Self::USER, row);
        }
    }

    /// Gives `user` these rows as they are, bypassing the RPC and its limits: a server that
    /// holds, or answers with, more than the real one would.
    pub fn seed(&self, user: &str, rows: Vec<Row>) {
        let mut s = lock(&self.state);
        for row in rows {
            s.records.insert(user, row);
        }
    }

    /// Every row account `user` holds.
    pub fn records_of(&self, user: &str) -> Vec<Row> {
        lock(&self.state).records.of(user)
    }

    /// Sets the server clock (ms since the epoch).
    pub fn set_now_ms(&self, ms: u64) {
        lock(&self.state).now_ms = Some(ms);
    }

    /// Sets every account's storage quota (bytes of envelopes).
    pub fn set_quota_bytes(&self, bytes: usize) {
        lock(&self.state).records.quota_bytes = bytes;
    }

    /// Method and path of every request so far (no headers or bodies).
    pub fn log(&self) -> Vec<String> {
        lock(&self.state).log.clone()
    }

    fn session(s: &mut State, user: &str) -> Value {
        let access = Self::token(s, "access");
        let refresh = Self::token(s, "refresh");
        s.refresh.insert(refresh.clone());
        s.owners.insert(refresh.clone(), user.to_owned());
        s.access.insert(access.clone(), refresh.clone());
        json!({
            "access_token": access,
            "token_type": "bearer",
            "expires_in": 3600,
            "refresh_token": refresh,
            "user": { "id": user, "email": Self::EMAIL },
        })
    }

    fn auth(&self, path: &str, req: &ApiRequest) -> ApiResponse {
        let body: Value = match req.body.as_deref().map(serde_json::from_str) {
            Some(Ok(v)) => v,
            _ => return bad(),
        };
        let mut s = lock(&self.state);
        match path {
            "/auth/v1/token?grant_type=pkce" => {
                let (Some(code), Some(verifier)) =
                    (body["auth_code"].as_str(), body["code_verifier"].as_str())
                else {
                    return bad();
                };
                // Single use, whatever the outcome.
                match s.codes.remove(code) {
                    Some((ch, user)) if ch == challenge_of(verifier) => {
                        answer(200, Self::session(&mut s, &user))
                    }
                    _ => answer(400, json!({ "error_code": "flow_state_not_found" })),
                }
            }
            "/auth/v1/token?grant_type=refresh_token" => {
                let Some(old) = body["refresh_token"].as_str() else {
                    return bad();
                };
                if !s.refresh.remove(old) {
                    return answer(400, json!({ "error_code": "refresh_token_not_found" }));
                }
                s.refreshes += 1;
                s.access.retain(|_, r| r != old);
                let user = s.owners.remove(old).unwrap_or_default();
                answer(200, Self::session(&mut s, &user))
            }
            "/auth/v1/logout?scope=local" => {
                let Some(refresh) = Self::bearer(&s, req) else {
                    return answer(401, json!({}));
                };
                s.logouts += 1;
                s.refresh.remove(&refresh);
                s.access.retain(|_, r| *r != refresh);
                ApiResponse {
                    status: 204,
                    body: String::new(),
                }
            }
            "/auth/v1/logout?scope=others" => {
                let Some(mine) = Self::bearer(&s, req) else {
                    return answer(401, json!({}));
                };
                let user = s.owners.get(&mine).cloned().unwrap_or_default();
                let others: Vec<String> = s
                    .owners
                    .iter()
                    .filter(|(r, u)| **u == user && **r != mine)
                    .map(|(r, _)| r.clone())
                    .collect();
                for r in &others {
                    s.refresh.remove(r);
                    s.owners.remove(r);
                    s.access.retain(|_, a| a != r);
                }
                s.others_revoked += others.len();
                ApiResponse {
                    status: 204,
                    body: String::new(),
                }
            }
            _ => answer(404, json!({})),
        }
    }

    /// The session's refresh token if the request carries a live access token.
    fn bearer(s: &State, req: &ApiRequest) -> Option<String> {
        let token = req.header("Authorization")?.strip_prefix("Bearer ")?;
        s.access.get(token).cloned()
    }

    fn rest(&self, req: &ApiRequest) -> ApiResponse {
        let user = {
            let s = lock(&self.state);
            let Some(refresh) = Self::bearer(&s, req) else {
                return answer(401, json!({ "message": "JWT expired" }));
            };
            s.owners.get(&refresh).cloned().unwrap_or_default()
        };
        let (path, query) = req
            .path_and_query
            .split_once('?')
            .unwrap_or((&req.path_and_query, ""));
        match (req.method, path) {
            (Method::Get, "/rest/v1/records") => {
                return lock(&self.state).records.select(&user, query);
            }
            (Method::Post, "/rest/v1/rpc/put_records") => {
                let Some(Ok(args)) = req.body.as_deref().map(serde_json::from_str::<Value>) else {
                    return bad();
                };
                let mut s = lock(&self.state);
                let now = s.now_ms.unwrap_or_else(system_ms);
                return s.records.put(&user, &args, now);
            }
            (Method::Post, "/rest/v1/rpc/put_escrow") => {
                let Some(Ok(args)) = req.body.as_deref().map(serde_json::from_str::<Value>) else {
                    return bad();
                };
                let (Some(data), Some(generation)) = (
                    args["escrow_data"].as_str().and_then(from_bytea),
                    args["generation"].as_i64(),
                ) else {
                    return bad();
                };
                lock(&self.state).escrow.insert(user, (data, generation));
                return answer(200, Value::Null);
            }
            (Method::Post, "/rest/v1/rpc/read_escrow") => {
                let row = lock(&self.state).escrow.get(&user).cloned();
                return answer(
                    200,
                    match row {
                        Some((data, generation)) => {
                            json!([{ "escrow_data": bytea(&data), "generation": generation }])
                        }
                        None => json!([]),
                    },
                );
            }
            (Method::Post, "/rest/v1/rpc/delete_escrow") => {
                lock(&self.state).escrow.remove(&user);
                return answer(200, Value::Null);
            }
            _ => {}
        }
        let d = &self.dir;
        match (req.method, path) {
            (Method::Get, "/rest/v1/account_epoch") => done(d.epoch(), |e| {
                if e == 0 {
                    json!([])
                } else {
                    json!([{ "epoch": e }])
                }
            }),
            (Method::Get, "/rest/v1/devices") => done(d.devices(), |list| {
                Value::Array(
                    list.iter()
                        .map(|x| {
                            json!({ "device_id": x.id.0, "name": x.name,
                                    "public_key": bytea(&x.public.0) })
                        })
                        .collect(),
                )
            }),
            (Method::Get, "/rest/v1/wrapped_keyrings") => {
                let Some(id) = parse_query(query)
                    .and_then(|q| single(&q, "device_id").map(str::to_owned))
                    .and_then(|v| v.strip_prefix("eq.").map(str::to_owned))
                    .and_then(|v| uuid_of(&Value::from(v)))
                else {
                    return bad();
                };
                done(d.wrapped_for(&id), |w| match w {
                    Some(w) => json!([{ "wrapped": bytea(&w.0) }]),
                    None => json!([]),
                })
            }
            (Method::Get, "/rest/v1/approval_requests") => done(d.pending(), |list| {
                Value::Array(
                    list.iter()
                        .map(|r| {
                            let resp = r.response.as_ref();
                            json!({
                                "device_id": r.device.id.0,
                                "name": r.device.name,
                                "public_key": bytea(&r.device.public.0),
                                "commitment": bytea(&r.commit),
                                "approver_id": resp.map(|p| p.approver.0.clone()),
                                "approver_key": resp.map(|p| bytea(&p.public.0)),
                                "approver_nonce": resp.map(|p| bytea(&p.nonce)),
                                "revealed_nonce": r.reveal.map(|n| bytea(&n)),
                            })
                        })
                        .collect(),
                )
            }),
            (Method::Post, p) if p.starts_with("/rest/v1/rpc/") => {
                let args: Value = match req.body.as_deref().map(serde_json::from_str) {
                    Some(Ok(v)) => v,
                    _ => return bad(),
                };
                self.rpc(&p["/rest/v1/rpc/".len()..], &args)
                    .unwrap_or_else(bad)
            }
            _ => answer(404, json!({})),
        }
    }

    /// `None` is a malformed call (400).
    fn rpc(&self, name: &str, a: &Value) -> Option<ApiResponse> {
        let d = &self.dir;
        Some(match name {
            "has_account_key" => done(d.has_account_key(), Value::from),
            "read_recovery" => done(d.recovery(), |r| match r {
                Some((rec, w)) => {
                    json!([{ "recipient": bytea(&rec.to_bytes()), "wrapped": bytea(&w.0) }])
                }
                None => json!([]),
            }),
            "commit" => {
                let (expected, c) = commit_of(a)?;
                done(d.commit(expected, c), Value::from)
            }
            "request_approval" => {
                let info = info_of(a)?;
                let commit = bytes_n::<32>(&a["commitment"])?;
                done(d.request_approval(info, commit), |()| Value::Null)
            }
            "respond_pairing" => {
                let id = uuid_of(&a["device_id"])?;
                let r = PairResponse {
                    approver: uuid_of(&a["approver_id"])?,
                    public: DevicePublic(bytes_n::<32>(&a["approver_key"])?),
                    nonce: bytes_n::<16>(&a["approver_nonce"])?,
                };
                done(d.respond(&id, r), |()| Value::Null)
            }
            "reveal_pairing" => {
                let id = uuid_of(&a["device_id"])?;
                let nonce = bytes_n::<16>(&a["nonce"])?;
                done(d.reveal(&id, nonce), |()| Value::Null)
            }
            "deny_pairing" => {
                let id = uuid_of(&a["device_id"])?;
                done(d.deny(&id), |()| Value::Null)
            }
            _ => answer(404, json!({})),
        })
    }
}

impl ApiHttp for MockSupabase {
    fn send(&self, req: &ApiRequest) -> Result<ApiResponse, NetError> {
        {
            let mut s = lock(&self.state);
            let line = format!("{} {}", req.method.as_str(), req.path_and_query);
            s.log.push(line);
            if std::mem::take(&mut s.offline_next) {
                return Err(NetError::Offline);
            }
            if let Some(status) = s.fail_next.take() {
                return Ok(answer(status, json!({})));
            }
        }
        let path = req.path_and_query.as_str();
        if path.starts_with("/auth/v1/") {
            // GoTrue is not PostgREST: a profile header there means a request was built wrong.
            if has_profile(req) {
                return Ok(bad());
            }
            Ok(self.auth(path, req))
        } else if path.starts_with("/rest/v1/") {
            if !names_schema(req) {
                return Ok(wrong_schema());
            }
            Ok(self.rest(req))
        } else {
            Ok(answer(404, json!({})))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signed_in(mock: &MockSupabase) -> String {
        let code = mock.issue_code("v".repeat(43).as_str());
        let body = json!({ "auth_code": code, "code_verifier": "v".repeat(43) }).to_string();
        let res = mock
            .send(&ApiRequest::post("/auth/v1/token?grant_type=pkce", body))
            .unwrap();
        assert_eq!(res.status, 200, "{}", res.body);
        let v: Value = serde_json::from_str(&res.body).unwrap();
        v["access_token"].as_str().unwrap().to_owned()
    }

    fn signed_in_as_user(mock: &MockSupabase, user: &str) -> String {
        let code = mock.issue_code_as(&challenge_of("v".repeat(43).as_str()), user);
        let body = json!({ "auth_code": code, "code_verifier": "v".repeat(43) }).to_string();
        let res = mock
            .send(&ApiRequest::post("/auth/v1/token?grant_type=pkce", body))
            .unwrap();
        assert_eq!(res.status, 200, "{}", res.body);
        let v: Value = serde_json::from_str(&res.body).unwrap();
        v["access_token"].as_str().unwrap().to_owned()
    }

    #[test]
    fn logout_others_keeps_the_caller_and_ends_the_rest_of_that_account() {
        let mock = MockSupabase::new();
        let mine = signed_in_as_user(&mock, "user1");
        let other = signed_in_as_user(&mock, "user1");
        let stranger = signed_in_as_user(&mock, "user2");
        let call = |token: &str, path: &str| {
            let req = ApiRequest::post(path, "{}".into()).bearer(token);
            mock.send(&req).unwrap().status
        };
        assert_eq!(call(&mine, "/auth/v1/logout?scope=others"), 204);
        assert_eq!(mock.others_revoked(), 1);
        let read = |t: &str| {
            let req = ApiRequest::rpc("read_escrow", "{}".into()).bearer(t);
            mock.send(&req).unwrap().status
        };
        assert_eq!(read(&mine), 200);
        assert_eq!(read(&other), 401, "the other session is gone");
        assert_eq!(read(&stranger), 200, "another account is untouched");
    }

    #[test]
    fn escrow_rpcs_are_per_account() {
        let mock = MockSupabase::new();
        // Use different user IDs to test per-account isolation
        let token1 = signed_in_as_user(&mock, "user1");
        let token2 = signed_in_as_user(&mock, "user2");

        // Put escrow for user1 (recovery code bytes [0x01, 0x02, 0x03])
        let put = ApiRequest::rpc(
            "put_escrow",
            json!({"escrow_data": "\\x010203", "generation": 1}).to_string(),
        )
        .bearer(&token1);
        assert_eq!(mock.send(&put).unwrap().status, 200);

        // Read for user1 gets it
        let read1 = ApiRequest::rpc("read_escrow", "{}".into()).bearer(&token1);
        let res1 = mock.send(&read1).unwrap();
        assert_eq!(res1.status, 200);
        // The body is a JSON array; check it contains the expected entry
        let parsed: Value = serde_json::from_str(&res1.body).unwrap();
        assert_eq!(parsed.as_array().unwrap().len(), 1);
        let entry = &parsed.as_array().unwrap()[0];
        assert_eq!(entry["generation"].as_i64(), Some(1));
        // escrow_data hex should start with 010203 (bytes 0x01, 0x02, 0x03)
        let ed = entry["escrow_data"].as_str().unwrap();
        assert!(
            ed.contains("010203"),
            "escrow_data {:?} should contain 010203",
            ed
        );

        // Read for user2 gets empty (different account)
        let read2 = ApiRequest::rpc("read_escrow", "{}".into()).bearer(&token2);
        let res2 = mock.send(&read2).unwrap();
        assert_eq!(res2.status, 200);
        let parsed2: Value = serde_json::from_str(&res2.body).unwrap();
        assert_eq!(
            parsed2.as_array().unwrap().len(),
            0,
            "user2 should see no escrow"
        );

        // Delete for user1
        let delete = ApiRequest::rpc("delete_escrow", "{}".into()).bearer(&token1);
        assert_eq!(mock.send(&delete).unwrap().status, 200);

        // Read for user1 now empty
        let read1_empty = ApiRequest::rpc("read_escrow", "{}".into()).bearer(&token1);
        let res1_empty = mock.send(&read1_empty).unwrap();
        assert_eq!(res1_empty.status, 200);
        let parsed_empty: Value = serde_json::from_str(&res1_empty.body).unwrap();
        assert_eq!(
            parsed_empty.as_array().unwrap().len(),
            0,
            "user1 escrow should be deleted after delete_escrow"
        );
    }

    #[test]
    fn rest_requests_without_the_peeper_profile_are_refused() {
        let mock = MockSupabase::new();
        let token = signed_in(&mock);

        let bare = ApiRequest::get("/rest/v1/account_epoch?select=epoch").bearer(&token);
        assert_eq!(mock.send(&bare).unwrap().status, 406);
        let mut wrong = ApiRequest::get("/rest/v1/account_epoch?select=epoch").bearer(&token);
        wrong.headers.push(("Accept-Profile", "public".into()));
        assert_eq!(mock.send(&wrong).unwrap().status, 406);
        let mut swapped = ApiRequest::get("/rest/v1/account_epoch?select=epoch").bearer(&token);
        swapped.headers.push(("Content-Profile", DB_SCHEMA.into()));
        assert_eq!(mock.send(&swapped).unwrap().status, 406);
        let rpc = ApiRequest::post("/rest/v1/rpc/has_account_key", "{}".into()).bearer(&token);
        assert_eq!(mock.send(&rpc).unwrap().status, 406);

        let good = ApiRequest::rest_get("account_epoch?select=epoch").bearer(&token);
        assert_eq!(mock.send(&good).unwrap().status, 200);
        let good = ApiRequest::rpc("has_account_key", "{}".into()).bearer(&token);
        assert_eq!(mock.send(&good).unwrap().status, 200);
    }

    #[test]
    fn auth_requests_with_a_profile_header_are_refused() {
        let mock = MockSupabase::new();
        let mut req = ApiRequest::post("/auth/v1/token?grant_type=refresh_token", "{}".into());
        req.headers.push(("Content-Profile", DB_SCHEMA.into()));
        assert_eq!(mock.send(&req).unwrap().status, 400);
    }
}
