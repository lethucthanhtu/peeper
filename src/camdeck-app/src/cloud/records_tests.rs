use std::sync::Arc;

use camdeck_core::secret::InMemorySecretStore;

use super::*;
use crate::cloud::auth;
use crate::cloud::http::{ApiHttp, ApiRequest, ApiResponse, NetError};
use crate::cloud::mock::MockSupabase;
use crate::cloud::pkce::challenge_of;

const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
const OTHER: &str = "11111111-2c55-4b1d-9a3a-6f1b2a9c0e11";
const W: &str = "00000000-0000-4000-8000-000000000001";
const NOW: u64 = 1_800_000_000_000;

fn signed_in(mock: &Arc<MockSupabase>, user: &str) -> SupabaseRecords {
    let s = Arc::new(Sessions::new(
        mock.clone(),
        Arc::new(InMemorySecretStore::new()),
    ));
    let code = mock.issue_code_as(&challenge_of(VERIFIER), user);
    let t = auth::exchange(s.http(), &code, VERIFIER, s.now()).expect("exchange");
    s.begin(t).expect("begin");
    SupabaseRecords::new(s)
}

fn setup() -> (Arc<MockSupabase>, SupabaseRecords) {
    let mock = Arc::new(MockSupabase::new());
    mock.set_now_ms(NOW);
    let t = signed_in(&mock, MockSupabase::USER);
    (mock, t)
}

fn id(n: usize) -> String {
    format!("00000000-0000-4000-8000-{n:012}")
}

fn stamp(ms: u64) -> String {
    format!("{ms:013}-000000-{W}")
}

fn row(n: usize, ms: u64, envelope: Option<&[u8]>) -> Row {
    Row {
        record_id: id(n),
        kind: "camera".to_owned(),
        hlc: stamp(ms),
        deleted: envelope.is_none(),
        envelope: envelope.map(<[u8]>::to_vec),
    }
}

fn bare(mut r: Row) -> Row {
    r.envelope = None;
    r
}

fn record_gets(mock: &MockSupabase) -> usize {
    mock.log()
        .iter()
        .filter(|l| l.starts_with("GET /rest/v1/records"))
        .count()
}

#[test]
fn rows_round_trip_with_envelopes_and_tombstones() {
    let (_mock, t) = setup();
    let live = row(1, NOW, Some(&[0, 1, 0xfe, 0xff]));
    let gone = row(2, NOW, None);
    assert_eq!(t.put(&[live.clone(), gone.clone()]), Ok(2));
    assert_eq!(t.list(None), Ok(vec![bare(live.clone()), gone.clone()]));
    assert_eq!(t.fetch(&[id(2), id(1), id(9)]), Ok(vec![live, gone]));
    assert_eq!(t.user_id().as_deref(), Some(MockSupabase::USER));
}

#[test]
fn older_or_equal_stamps_are_not_written() {
    let (mock, t) = setup();
    assert_eq!(t.put(&[row(1, NOW, Some(b"new"))]), Ok(1));
    assert_eq!(t.put(&[row(1, NOW, Some(b"same"))]), Ok(0));
    assert_eq!(t.put(&[row(1, NOW - 1, None)]), Ok(0));
    let held = mock.records_of(MockSupabase::USER);
    assert_eq!(held[0].envelope.as_deref(), Some(&b"new"[..]));
}

#[test]
fn listing_pages_and_filters_by_stamp() {
    let (mock, t) = setup();
    let rows: Vec<_> = (0..LIST_PAGE + 20)
        .map(|n| row(n, NOW + n as u64, None))
        .collect();
    for chunk in rows.chunks(100) {
        assert_eq!(t.put(chunk), Ok(chunk.len()));
    }
    let before = record_gets(&mock);
    assert_eq!(t.list(None), Ok(rows.clone()));
    assert_eq!(record_gets(&mock) - before, 2);
    let since = stamp(NOW + LIST_PAGE as u64 + 17);
    assert_eq!(t.list(Some(&since)), Ok(rows[LIST_PAGE + 18..].to_vec()));
    assert_eq!(
        t.list(Some("x&deleted=eq.true")),
        Err(TransportError::Rejected)
    );
}

#[test]
fn fetch_goes_in_chunks_and_refuses_ids_that_are_not_uuids() {
    let (mock, t) = setup();
    let rows: Vec<_> = (0..FETCH_CHUNK * 2 + 1)
        .map(|n| row(n, NOW, Some(b"e")))
        .collect();
    t.put(&rows).expect("put");
    let ids: Vec<_> = rows.iter().map(|r| r.record_id.clone()).collect();
    let before = record_gets(&mock);
    assert_eq!(t.fetch(&ids), Ok(rows));
    assert_eq!(record_gets(&mock) - before, 3);
    let before = mock.log().len();
    assert_eq!(
        t.fetch(&[id(1), "1)&kind=eq.x".to_owned()]),
        Err(TransportError::Rejected)
    );
    assert_eq!(mock.log().len(), before, "nothing sent");
}

#[test]
fn accounts_only_see_their_own_rows() {
    let (mock, mine) = setup();
    let theirs = signed_in(&mock, OTHER);
    mine.put(&[row(1, NOW, Some(b"mine"))]).expect("put");
    assert_eq!(theirs.list(None), Ok(Vec::new()));
    assert_eq!(theirs.fetch(&[id(1)]), Ok(Vec::new()));
    // The same record id in another account is another row, not an overwrite.
    assert_eq!(theirs.put(&[row(1, NOW + 1, Some(b"theirs"))]), Ok(1));
    let held = mock.records_of(MockSupabase::USER);
    assert_eq!(held[0].envelope.as_deref(), Some(&b"mine"[..]));
}

#[test]
fn server_refusals_map_to_what_the_user_can_do() {
    let (mock, t) = setup();
    let r = [row(1, NOW, Some(b"e"))];
    mock.fail_next(429);
    assert_eq!(t.put(&r), Err(TransportError::Limited));
    mock.fail_next(500);
    assert_eq!(t.list(None), Err(TransportError::Server));
    mock.offline_next();
    assert_eq!(t.list(None), Err(TransportError::Offline));
    let ahead = [row(2, NOW + 24 * 60 * 60 * 1000 + 1, None)];
    assert_eq!(t.put(&ahead), Err(TransportError::Rejected));
    mock.set_quota_bytes(0);
    assert_eq!(t.put(&r), Err(TransportError::Full));
    mock.expire_access();
    mock.revoke_refresh();
    assert_eq!(t.list(None), Err(TransportError::SignIn));
    assert_eq!(t.user_id(), None);
}

fn many(n: usize, envelope: Option<&[u8]>) -> Vec<Row> {
    (0..n).map(|i| row(i, NOW, envelope)).collect()
}

#[test]
fn a_listing_is_capped() {
    let (mock, t) = setup();
    mock.seed(MockSupabase::USER, many(MAX_LIST_ROWS, None));
    assert_eq!(t.list(None).map(|rows| rows.len()), Ok(MAX_LIST_ROWS));
    mock.seed(MockSupabase::USER, vec![row(MAX_LIST_ROWS, NOW, None)]);
    assert_eq!(t.list(None), Err(TransportError::Rejected));
}

#[test]
fn a_fetch_is_capped_in_bytes() {
    let (mock, t) = setup();
    let envelope = vec![7_u8; 256 * 1024];
    let rows = many(MAX_PULL_BYTES / envelope.len() + 1, Some(&envelope));
    let ids: Vec<_> = rows.iter().map(|r| r.record_id.clone()).collect();
    mock.seed(MockSupabase::USER, rows);
    let (all_but_one, _) = ids.split_at(ids.len() - 1);
    assert_eq!(t.fetch(all_but_one).map(|r| r.len()), Ok(all_but_one.len()));
    assert_eq!(t.fetch(&ids), Err(TransportError::Rejected));
}

/// A server that answers a fetch with every row, not just the ones asked for.
struct Greedy(Arc<MockSupabase>);

impl ApiHttp for Greedy {
    fn send(&self, req: &ApiRequest) -> Result<ApiResponse, NetError> {
        let mut req = req.clone();
        if let Some((head, _)) = req.path_and_query.split_once("&record_id=in.(") {
            req.path_and_query = head.to_owned();
        }
        self.0.send(&req)
    }
}

#[test]
fn rows_nobody_asked_for_are_dropped() {
    let mock = Arc::new(MockSupabase::new());
    mock.set_now_ms(NOW);
    let s = Arc::new(Sessions::new(
        Arc::new(Greedy(mock.clone())),
        Arc::new(InMemorySecretStore::new()),
    ));
    let code = mock.issue_code_as(&challenge_of(VERIFIER), MockSupabase::USER);
    let tokens = auth::exchange(s.http(), &code, VERIFIER, s.now()).expect("exchange");
    s.begin(tokens).expect("begin");
    let t = SupabaseRecords::new(s);
    let rows = many(5, Some(b"e"));
    mock.seed(MockSupabase::USER, rows.clone());
    assert_eq!(
        t.fetch(&[id(1), id(3)]),
        Ok(vec![rows[1].clone(), rows[3].clone()])
    );
}
