//! Live sync contract test against a LOCAL Supabase stack (`scripts/sync-live-test.ps1`).
//!
//! Ignored by default and gated by `PEEPER_TEST_SYNC_URL` / `PEEPER_TEST_SYNC_KEY`, which must
//! point at a loopback stack. With `CAMDECK_REQUIRE_SYNC_LIVE=1` a missing stack is a failure.
//! Each run signs up fresh throwaway users. Prints one `SCENARIO <x> PASS|FAIL` line per step and
//! never the URL, the key, an email, a token or a synced value. Scenario g runs before f, which
//! signs A out.

mod bridge_login;
mod device;
mod stack;

use std::sync::Arc;

use camdeck_sync::KdfParams;

use crate::cloud::auth::{self, AuthError};
use crate::cloud::http::{ApiHttp, ApiRequest};
use crate::cloud::records::RecordTransport;
use crate::sync_escrow::{Escrow, EscrowMode};
use device::{Device, now_ms, payload};
use stack::{KEY_VAR, PlainHttp, REQUIRE_VAR, URL_VAR, User};

type Step<T> = Result<T, String>;

fn ensure(ok: bool, what: &str) -> Step<()> {
    if ok { Ok(()) } else { Err(what.to_owned()) }
}

/// Stops the run on a failed step of a scenario.
fn step<T>(scenario: char, result: Step<T>) -> T {
    result.unwrap_or_else(|why| {
        println!("SCENARIO {scenario} FAIL");
        panic!("scenario {scenario}: {why}");
    })
}

/// Runs the last step of a scenario and prints its result line.
fn check<T>(scenario: char, result: Step<T>) -> T {
    let v = step(scenario, result);
    println!("SCENARIO {scenario} PASS");
    v
}

fn stack() -> Option<Arc<PlainHttp>> {
    let (Ok(url), Ok(key)) = (std::env::var(URL_VAR), std::env::var(KEY_VAR)) else {
        let required = std::env::var(REQUIRE_VAR).is_ok_and(|v| v == "1");
        assert!(
            !required,
            "{URL_VAR} and {KEY_VAR} are not set but {REQUIRE_VAR}=1"
        );
        eprintln!("live sync test skipped: no local stack configured");
        return None;
    };
    let http = PlainHttp::loopback(&url, &key);
    assert!(
        http.is_some(),
        "{URL_VAR} must be http:// on a loopback host with a port"
    );
    http.map(Arc::new)
}

#[test]
#[ignore = "needs a local Supabase stack; run scripts/sync-live-test.ps1"]
fn live_sync_two_devices_one_account() {
    let Some(http) = stack() else { return };
    let user = User::random();
    let first = step('a', user.sign_up(&http));
    let old_refresh = first.refresh_token.clone();
    let mut a = step('a', Device::new(&http, first));

    // (a) A creates the account key, stores the Easy escrow and pushes 3 sealed cameras.
    let ids: Vec<String> = (0..3).map(|_| uuid::Uuid::new_v4().to_string()).collect();
    let (ring_a, first_stamp) = check(
        'a',
        (|| {
            let code = a
                .keys()
                .first_setup(KdfParams::FLOOR)
                .map_err(|e| format!("setup: {e:?}"))?;
            ensure(
                Escrow::new(a.dir.clone()).publish(&*a.dir, &code),
                "escrow not stored",
            )?;
            let ring = a.keys().keyring().map_err(|e| format!("keyring: {e:?}"))?;
            let mut stamps = Vec::new();
            for (n, id) in ids.iter().enumerate() {
                let (stamp, stored) = a.write(&ring, id, Some(&payload(&format!("Cam {n}"))))?;
                ensure(stored == 1, "a camera row was not stored")?;
                stamps.push(stamp);
            }
            Ok((ring, stamps.swap_remove(0)))
        })(),
    );

    // (b) B, a second session of the same user, unlocks from the escrow and opens all 3.
    let mut b = step('b', Device::new(&http, step('b', user.sign_in(&http))));
    let (ring_b, seen_b) = check(
        'b',
        (|| {
            let escrow = Escrow::new(b.dir.clone());
            let mode = escrow.mode(&*b.dir).map_err(|e| format!("mode: {e:?}"))?;
            ensure(mode == EscrowMode::Easy, "escrow mode is not Easy")?;
            ensure(escrow.unlock(&b.keys(), &*b.dir), "escrow unlock failed")?;
            let ring = b.keys().keyring().map_err(|e| format!("keyring: {e:?}"))?;
            let opened = b.pull(&ring, None)?;
            ensure(opened.unreadable.is_empty(), "B could not open a row")?;
            let mut got: Vec<&str> = opened.rows.iter().map(|r| r.record_id.as_str()).collect();
            let mut want: Vec<&str> = ids.iter().map(String::as_str).collect();
            got.sort_unstable();
            want.sort_unstable();
            ensure(got == want, "B did not get the 3 cameras")?;
            let intact = opened.rows.iter().all(|r| {
                let n = ids.iter().position(|id| *id == r.record_id);
                n.is_some_and(|n| r.payload == Some(payload(&format!("Cam {n}"))))
            });
            ensure(intact, "a camera came back with the wrong content")?;
            Ok((ring, opened.max_hlc))
        })(),
    );

    // (c) B renames one camera; A pulls it; a stale write from A loses to the newer stamp.
    check(
        'c',
        (|| {
            let since = a.pull(&ring_a, None)?.max_hlc;
            let (edit, stored) = b.write(&ring_b, &ids[0], Some(&payload("Renamed")))?;
            ensure(stored == 1, "B's edit was not stored")?;
            let got = a.pull(&ring_a, since.as_ref())?;
            let row = got
                .rows
                .iter()
                .find(|r| r.record_id == ids[0])
                .ok_or("edit not pulled")?;
            ensure(
                row.hlc == edit && row.payload == Some(payload("Renamed")),
                "wrong edit",
            )?;
            let kept = a.put_at(&ring_a, &ids[0], &first_stamp, &payload("Stale"))?;
            ensure(kept == 0, "an older stamp overwrote the newer edit")?;
            let now = b.pull(&ring_b, None)?;
            let row = now.rows.iter().find(|r| r.record_id == ids[0]);
            ensure(
                row.is_some_and(|r| r.hlc == edit && r.payload == Some(payload("Renamed"))),
                "the stale write changed the stored edit",
            )
        })(),
    );

    // (d) A deletes a camera; the sealed tombstone reaches B.
    check(
        'd',
        (|| {
            let (stamp, stored) = a.write(&ring_a, &ids[1], None)?;
            ensure(stored == 1, "tombstone not stored")?;
            let got = b.pull(&ring_b, seen_b.as_ref())?;
            let row = got
                .rows
                .iter()
                .find(|r| r.record_id == ids[1])
                .ok_or("tombstone not pulled")?;
            ensure(
                row.hlc == stamp && row.payload.is_none(),
                "B did not see the delete",
            )
        })(),
    );

    // (e) Another user reads none of the first user's records.
    check(
        'e',
        (|| {
            let other = Device::new(&http, User::random().sign_up(&http)?)?;
            let listed = other
                .records
                .list(None)
                .map_err(|e| format!("list: {e:?}"))?;
            let fetched = other.records.fetch(&ids);
            ensure(listed.is_empty(), "another user listed the records")?;
            ensure(
                fetched.is_ok_and(|rows| rows.is_empty()),
                "another user fetched a record",
            )
        })(),
    );

    // (g) A pushes a cloud bridge sign-in; B opens only its allowed fields; nobody else sees it.
    check(
        'g',
        bridge_login::scenario(&http, &mut a, &ring_a, &mut b, &ring_b),
    );

    // (f) After A signs out its old access and refresh tokens are refused.
    check(
        'f',
        (|| {
            let old = a.sessions.access_token().map_err(|_| "no token")?;
            let status = |req: ApiRequest| {
                let res = http.send(&req.bearer(&old));
                res.map(|r| r.status).map_err(|e| format!("send: {e:?}"))
            };
            let me = || ApiRequest::get("/auth/v1/user");
            let rpc = || ApiRequest::rpc("read_escrow", "{}".into());
            ensure(status(me())? == 200, "GoTrue refused a live token")?;
            ensure(status(rpc())? == 200, "read_escrow refused a live token")?;
            a.sessions.sign_out();
            let after = status(me())?;
            ensure(
                matches!(after, 401 | 403),
                "GoTrue still accepts the old token",
            )?;
            ensure(
                status(rpc())? == 401,
                "read_escrow did not refuse the ended session",
            )?;
            let again = auth::refresh(&*http, &old_refresh, now_ms() / 1000);
            ensure(
                matches!(again, Err(AuthError::Refused)),
                "the old refresh token still works",
            )
        })(),
    );
}
