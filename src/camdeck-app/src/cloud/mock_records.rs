//! The `records` table and the `put_records` RPC of the mock backend, with the rules the server
//! enforces (`docs/sync-backend.md`): owner-only rows, shape and size limits, the clock-stamp
//! format, stamps at most a day ahead, monotonic upserts, the hourly call limit and the account
//! quota. Tests only.

use std::collections::BTreeMap;

use camdeck_sync::records::Row;
use serde_json::{Map, Value, json};

use super::http::ApiResponse;
use super::wire::{bytea, from_bytea, parse_query, single};

const MAX_ROWS: usize = 100;
const MAX_ENVELOPE: usize = 256 * 1024;
const MAX_CALL_BYTES: usize = 1024 * 1024;
const MAX_ACCOUNT_ROWS: usize = 10_000;
const DAY_MS: u64 = 24 * 60 * 60 * 1000;

fn answer(status: u16, body: Value) -> ApiResponse {
    ApiResponse {
        status,
        body: body.to_string(),
    }
}

fn refuse(status: u16) -> ApiResponse {
    answer(
        status,
        json!({ "code": format!("PT{status}"), "message": "refused" }),
    )
}

fn is_lower_uuid(s: &str) -> bool {
    s.len() == 36
        && s.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_digit() || (b'a'..=b'f').contains(&b),
        })
}

/// `^[0-9]{13}-[0-9]{6}-<lower case uuid>$`; returns the stamp's milliseconds.
fn stamp_ms(s: &str) -> Option<u64> {
    let b = s.as_bytes();
    if b.len() != 13 + 1 + 6 + 1 + 36 || b[13] != b'-' || b[20] != b'-' {
        return None;
    }
    if !b[..13].iter().chain(&b[14..20]).all(u8::is_ascii_digit) || !is_lower_uuid(&s[21..]) {
        return None;
    }
    s[..13].parse().ok()
}

fn row_of(v: &Value) -> Option<Row> {
    let record_id = v["record_id"].as_str()?;
    uuid::Uuid::try_parse(record_id).ok()?;
    let kind = v["kind"].as_str()?;
    if kind.is_empty() || kind.chars().count() > 64 {
        return None;
    }
    let deleted = v["deleted"].as_bool()?;
    let envelope = match &v["envelope"] {
        Value::Null if deleted => None,
        Value::String(s) => Some(from_bytea(s)?),
        _ => return None,
    };
    Some(Row {
        record_id: record_id.to_lowercase(),
        kind: kind.to_owned(),
        hlc: v["hlc"].as_str()?.to_owned(),
        deleted,
        envelope,
    })
}

fn size(row: &Row) -> usize {
    row.envelope.as_ref().map_or(0, Vec::len)
}

/// Every account's rows, keyed by (user, record id).
pub(crate) struct RecordStore {
    rows: BTreeMap<(String, String), Row>,
    /// Account storage quota (bytes of envelopes).
    pub quota_bytes: usize,
    /// `put_records` calls an account may make; the hour never ends in tests.
    pub calls_left: usize,
    calls: BTreeMap<String, usize>,
}

impl Default for RecordStore {
    fn default() -> RecordStore {
        RecordStore {
            rows: BTreeMap::new(),
            quota_bytes: 32 * 1024 * 1024,
            calls_left: 600,
            calls: BTreeMap::new(),
        }
    }
}

impl RecordStore {
    /// Stores `row` for `user` as it is, bypassing the RPC.
    pub fn insert(&mut self, user: &str, row: Row) {
        self.rows
            .insert((user.to_owned(), row.record_id.clone()), row);
    }

    /// All of `user`'s rows.
    pub fn of(&self, user: &str) -> Vec<Row> {
        self.rows
            .iter()
            .filter(|((u, _), _)| u == user)
            .map(|(_, r)| r.clone())
            .collect()
    }

    /// `GET /rest/v1/records` for `user` (row level security: only their own rows).
    pub fn select(&self, user: &str, query: &str) -> ApiResponse {
        let Some(q) = parse_query(query) else {
            return refuse(400);
        };
        let Some(columns) = single(&q, "select") else {
            return refuse(400);
        };
        let columns: Vec<&str> = columns.split(',').collect();
        const KNOWN: [&str; 5] = ["record_id", "kind", "hlc", "deleted", "envelope"];
        if !columns.iter().all(|c| KNOWN.contains(c)) {
            return refuse(400);
        }
        let mut rows: Vec<&Row> = self
            .rows
            .iter()
            .filter(|((u, _), _)| u == user)
            .map(|(_, r)| r)
            .collect();
        for (name, value) in &q {
            rows = match (name.as_str(), value.as_str()) {
                ("select" | "order" | "limit" | "offset", _) => rows,
                ("deleted", "eq.false") => rows.into_iter().filter(|r| !r.deleted).collect(),
                ("hlc", v) if v.starts_with("gt.") => rows
                    .into_iter()
                    .filter(|r| r.hlc.as_str() > &v[3..])
                    .collect(),
                ("record_id", v) if v.starts_with("in.(") && v.ends_with(')') => {
                    let ids: Vec<&str> = v[4..v.len() - 1].split(',').collect();
                    rows.into_iter()
                        .filter(|r| ids.contains(&r.record_id.as_str()))
                        .collect()
                }
                _ => return refuse(400),
            };
        }
        match single(&q, "order") {
            None | Some("record_id.asc") => {}
            Some(_) => return refuse(400),
        }
        let num = |name| single(&q, name).map(str::parse::<usize>);
        let (offset, limit) = match (num("offset"), num("limit")) {
            (Some(Err(_)), _) | (_, Some(Err(_))) => return refuse(400),
            (o, l) => (
                o.and_then(Result::ok).unwrap_or(0),
                l.and_then(Result::ok).unwrap_or(usize::MAX),
            ),
        };
        let out: Vec<Value> = rows
            .into_iter()
            .skip(offset)
            .take(limit)
            .map(|r| {
                let mut m = Map::new();
                for c in &columns {
                    let v = match *c {
                        "record_id" => json!(r.record_id),
                        "kind" => json!(r.kind),
                        "hlc" => json!(r.hlc),
                        "deleted" => json!(r.deleted),
                        _ => json!(r.envelope.as_deref().map(bytea)),
                    };
                    m.insert((*c).to_owned(), v);
                }
                Value::Object(m)
            })
            .collect();
        answer(200, Value::Array(out))
    }

    /// `rpc/put_records` for `user` at server time `now_ms`.
    pub fn put(&mut self, user: &str, args: &Value, now_ms: u64) -> ApiResponse {
        let calls = self.calls.entry(user.to_owned()).or_default();
        if *calls >= self.calls_left {
            return refuse(429);
        }
        *calls += 1;
        let Some(list) = args["records"].as_array() else {
            return refuse(400);
        };
        if list.len() > MAX_ROWS {
            return refuse(400);
        }
        let Some(rows) = list.iter().map(row_of).collect::<Option<Vec<_>>>() else {
            return refuse(400);
        };
        for r in &rows {
            match stamp_ms(&r.hlc) {
                Some(ms) if ms <= now_ms + DAY_MS => {}
                _ => return refuse(400),
            }
            if size(r) > MAX_ENVELOPE {
                return refuse(413);
            }
        }
        if rows.iter().map(size).sum::<usize>() > MAX_CALL_BYTES {
            return refuse(413);
        }
        let mut next = self.rows.clone();
        let mut written = 0;
        for r in rows {
            let key = (user.to_owned(), r.record_id.clone());
            if next.get(&key).is_none_or(|old| r.hlc > old.hlc) {
                next.insert(key, r);
                written += 1;
            }
        }
        let usage = |m: &BTreeMap<(String, String), Row>| {
            let mine = m.iter().filter(|((u, _), _)| u == user);
            mine.fold((0, 0), |(n, b), (_, r)| (n + 1, b + size(r)))
        };
        let (old_rows, old_bytes) = usage(&self.rows);
        let (new_rows, new_bytes) = usage(&next);
        let grows = new_rows > old_rows || new_bytes > old_bytes;
        if grows && (new_rows > MAX_ACCOUNT_ROWS || new_bytes > self.quota_bytes) {
            return refuse(413);
        }
        self.rows = next;
        answer(200, json!(written))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const U: &str = "8d0e6a57-2c55-4b1d-9a3a-6f1b2a9c0e11";
    const OTHER: &str = "11111111-2c55-4b1d-9a3a-6f1b2a9c0e11";
    const W: &str = "00000000-0000-4000-8000-000000000001";
    const NOW: u64 = 1_800_000_000_000;

    fn id(n: u32) -> String {
        format!("00000000-0000-4000-8000-{n:012}")
    }

    fn stamp(ms: u64) -> String {
        format!("{ms:013}-000000-{W}")
    }

    fn wire(n: u32, ms: u64, env: Option<&[u8]>) -> Value {
        json!({ "record_id": id(n), "kind": "camera", "hlc": stamp(ms),
                "deleted": env.is_none(), "envelope": env.map(bytea) })
    }

    fn put(s: &mut RecordStore, user: &str, rows: Vec<Value>) -> ApiResponse {
        s.put(user, &json!({ "records": rows }), NOW)
    }

    #[test]
    fn upserts_only_newer_stamps_and_counts_them() {
        let mut s = RecordStore::default();
        let r = put(
            &mut s,
            U,
            vec![wire(1, NOW, Some(b"a")), wire(2, NOW, None)],
        );
        assert_eq!((r.status, r.body.as_str()), (200, "2"));
        let r = put(
            &mut s,
            U,
            vec![wire(1, NOW, Some(b"old")), wire(2, NOW + 1, None)],
        );
        assert_eq!((r.status, r.body.as_str()), (200, "1"));
        assert_eq!(s.of(U)[0].envelope.as_deref(), Some(&b"a"[..]));
    }

    #[test]
    fn refuses_bad_shapes_stamps_and_sizes() {
        let mut s = RecordStore::default();
        let too_many: Vec<_> = (0..101).map(|n| wire(n, NOW, None)).collect();
        assert_eq!(put(&mut s, U, too_many).status, 400);
        let mut upper = wire(1, NOW, None);
        upper["hlc"] = json!(format!("{NOW:013}-000000-{}", U.to_uppercase()));
        assert_eq!(put(&mut s, U, vec![upper]).status, 400);
        assert_eq!(
            put(&mut s, U, vec![wire(1, NOW + DAY_MS + 1, None)]).status,
            400
        );
        let mut live_without = wire(1, NOW, None);
        live_without["deleted"] = json!(false);
        assert_eq!(put(&mut s, U, vec![live_without]).status, 400);
        let big = vec![0; MAX_ENVELOPE + 1];
        assert_eq!(put(&mut s, U, vec![wire(1, NOW, Some(&big))]).status, 413);
        let quarter = vec![0; MAX_ENVELOPE];
        let five: Vec<_> = (0..5).map(|n| wire(n, NOW, Some(&quarter))).collect();
        assert_eq!(put(&mut s, U, five).status, 413);
        assert!(s.of(U).is_empty());
    }

    #[test]
    fn quota_refuses_growth_but_takes_shrinking_calls() {
        let mut s = RecordStore {
            quota_bytes: 4,
            ..RecordStore::default()
        };
        assert_eq!(
            put(&mut s, U, vec![wire(1, NOW, Some(b"abcd"))]).status,
            200
        );
        assert_eq!(put(&mut s, U, vec![wire(2, NOW, Some(b"e"))]).status, 413);
        s.quota_bytes = 1;
        assert_eq!(
            put(&mut s, U, vec![wire(1, NOW + 1, Some(b"ab"))]).status,
            200
        );
    }

    #[test]
    fn hourly_call_limit() {
        let mut s = RecordStore {
            calls_left: 1,
            ..RecordStore::default()
        };
        assert_eq!(put(&mut s, U, vec![]).status, 200);
        assert_eq!(put(&mut s, U, vec![]).status, 429);
        assert_eq!(put(&mut s, OTHER, vec![]).status, 200);
    }

    #[test]
    fn reads_are_owner_only_and_filtered() {
        let mut s = RecordStore::default();
        put(
            &mut s,
            U,
            vec![wire(1, NOW, Some(b"a")), wire(2, NOW + 5, None)],
        );
        put(&mut s, OTHER, vec![wire(3, NOW, Some(b"b"))]);
        let body = |r: ApiResponse| serde_json::from_str::<Value>(&r.body).expect("json");
        let all = body(s.select(U, "select=record_id,hlc&order=record_id.asc"));
        assert_eq!(all.as_array().map(Vec::len), Some(2));
        assert!(all[0].get("envelope").is_none());
        let live = body(s.select(U, "select=kind&deleted=eq.false"));
        assert_eq!(live, json!([{ "kind": "camera" }]));
        let since = body(s.select(U, &format!("select=record_id&hlc=gt.{}", stamp(NOW))));
        assert_eq!(since, json!([{ "record_id": id(2) }]));
        let q = format!("select=envelope&record_id=in.({},{})", id(1), id(3));
        assert_eq!(body(s.select(U, &q)), json!([{ "envelope": bytea(b"a") }]));
        let page = body(s.select(U, "select=record_id&limit=1&offset=1"));
        assert_eq!(page, json!([{ "record_id": id(2) }]));
        assert_eq!(s.select(U, "select=record_id&secret=eq.1").status, 400);
    }
}
