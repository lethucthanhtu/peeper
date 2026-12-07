//! SD-card recording index (`GET /v3/streaming/v2/records`) with bounded window splitting.
//!
//! Port of pyEzvizApi by RenierM26 (Apache-2.0, commit d6b15d06),
//! `streaming/cloud/recordings.py::query_recordings` and `_index_records`.
//!
//! The endpoint has no cursor: a window that returns `size` records or `isFinished=0` is
//! halved until it fits. A full one-second window or an exhausted query budget is an error,
//! never a silently partial catalogue.
//!
//! Times: the helper queries and reports UTC. pyEzvizApi passes UTC by default too, but its
//! timezone conversion (`streaming/ranges.py`) is not in the reference checkout, so whether
//! the device indexes in local time is unverified; the owner run checks it (docs §Records).

use std::fmt;

use miniz_oxide::inflate::stream::{InflateState, inflate};
use miniz_oxide::{DataFormat, MZFlush, MZStatus};
use serde_json::Value;

use crate::cloud::{civil, unix_from_civil};

pub const PAGE_SIZE: u32 = 100;
pub const MAX_QUERIES: u32 = 256;
pub const MAX_RECORDS: usize = 10_000;
const MAX_INFLATE: usize = 8 * 1024 * 1024;
const LIST_KEYS: [&str; 7] = [
    "records",
    "record",
    "files",
    "fileList",
    "videos",
    "videoList",
    "data",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordsError {
    BadRange,
    Fetch(String),
    BadPayload,
    BadRecord,
    SaturatedAtOneSecond,
    QueryBudget,
    RecordBudget,
}

impl fmt::Display for RecordsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RecordsError::BadRange => f.write_str("records: end must follow begin"),
            RecordsError::Fetch(e) => write!(f, "records: {e}"),
            RecordsError::BadPayload => f.write_str("records: invalid index payload"),
            RecordsError::BadRecord => f.write_str("records: invalid record"),
            RecordsError::SaturatedAtOneSecond => {
                f.write_str("records: index saturated at one second")
            }
            RecordsError::QueryBudget => {
                f.write_str("records: query budget exhausted; narrow the range")
            }
            RecordsError::RecordBudget => f.write_str("records: record budget exhausted"),
        }
    }
}

/// `YYYY-MM-DDTHH:MM:SS` (UTC), the query time format.
pub fn iso(unix: i64) -> String {
    let (y, m, d, hh, mm, ss) = civil(unix);
    format!("{y:04}-{m:02}-{d:02}T{hh:02}:{mm:02}:{ss:02}")
}

/// Base64 of a zlib stream, possibly followed by zero padding (31 bytes observed), inflating to
/// a JSON list.
pub fn decode_payload(s: &str) -> Result<Vec<Value>, RecordsError> {
    let raw = crate::cloud::b64url_decode(s.trim()).ok_or(RecordsError::BadPayload)?;
    let mut st = InflateState::new_boxed(DataFormat::Zlib);
    let mut out = Vec::new();
    let mut chunk = vec![0u8; 64 * 1024];
    let mut input = raw.as_slice();
    loop {
        let r = inflate(&mut st, input, &mut chunk, MZFlush::None);
        input = &input[r.bytes_consumed..];
        out.extend_from_slice(&chunk[..r.bytes_written]);
        if out.len() > MAX_INFLATE {
            return Err(RecordsError::BadPayload);
        }
        match r.status {
            Ok(MZStatus::StreamEnd) => break,
            Ok(_) if r.bytes_consumed == 0 && r.bytes_written == 0 => {
                return Err(RecordsError::BadPayload);
            }
            Ok(_) => {}
            Err(_) => return Err(RecordsError::BadPayload),
        }
    }
    if input.iter().any(|&b| b != 0) {
        return Err(RecordsError::BadPayload);
    }
    match serde_json::from_slice(&out) {
        Ok(Value::Array(v)) => Ok(v),
        _ => Err(RecordsError::BadPayload),
    }
}

/// Records of one response and whether the server marked it incomplete.
pub fn index_records(v: &Value) -> Result<(Vec<Value>, bool), RecordsError> {
    match v {
        Value::Array(a) => Ok((a.clone(), false)),
        Value::String(s) => Ok((decode_payload(s)?, false)),
        Value::Object(o) => {
            let key = LIST_KEYS
                .iter()
                .find(|k| o.contains_key(**k))
                .ok_or(RecordsError::BadPayload)?;
            let (r, inc) = index_records(&o[*key])?;
            let unfinished = matches!(o.get("isFinished"), Some(Value::Bool(false)))
                || o.get("isFinished").and_then(Value::as_i64) == Some(0);
            Ok((r, inc || unfinished))
        }
        _ => Err(RecordsError::BadPayload),
    }
}

/// Record time: epoch seconds or milliseconds (number or digits), `YYYYMMDDTHHMMSSZ` or
/// `YYYY-MM-DD[T ]HH:MM:SS[Z]`, read as UTC.
pub fn record_time(v: &Value) -> Option<i64> {
    let epoch = |n: i64| if n > 100_000_000_000 { n / 1000 } else { n };
    match v {
        Value::Number(n) => n.as_i64().map(epoch),
        Value::String(s) => {
            let s = s.trim();
            if !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) {
                return s.parse().ok().map(epoch);
            }
            let digits: String = s
                .trim_end_matches('Z')
                .chars()
                .filter(char::is_ascii_digit)
                .collect();
            let shape_ok = match s.len() {
                16 => s.as_bytes()[8] == b'T' && s.ends_with('Z'),
                19 | 20 => {
                    let b = s.as_bytes();
                    matches!(b[10], b'T' | b' ') && b[4] == b'-' && b[13] == b':'
                }
                _ => false,
            };
            if !shape_ok || digits.len() != 14 {
                return None;
            }
            let n = |a: usize, b: usize| digits[a..b].parse::<u32>().ok();
            let (y, mo, d, h, mi, se) = (
                n(0, 4)?,
                n(4, 6)?,
                n(6, 8)?,
                n(8, 10)?,
                n(10, 12)?,
                n(12, 14)?,
            );
            if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || se > 60 {
                return None;
            }
            Some(unix_from_civil(y as i64, mo, d, h, mi, se))
        }
        _ => None,
    }
}

fn interval(r: &Value) -> Result<(i64, i64), RecordsError> {
    let o = r.as_object().ok_or(RecordsError::BadRecord)?;
    let pick = |keys: [&str; 3]| keys.iter().find_map(|k| o.get(*k)).and_then(record_time);
    let s = pick(["B", "begin", "startTime"]).ok_or(RecordsError::BadRecord)?;
    let e = pick(["E", "end", "stopTime"]).ok_or(RecordsError::BadRecord)?;
    if e <= s {
        return Err(RecordsError::BadRecord);
    }
    Ok((s, e))
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Stats {
    pub queries: u32,
    pub splits: u32,
}

/// Recordings `(begin, end)` (Unix seconds, clipped to the range, sorted, deduplicated) in
/// `[begin, end)`. `fetch(start_iso, stop_iso, size)` performs one index request.
pub fn query<F>(
    mut fetch: F,
    begin: i64,
    end: i64,
) -> Result<(Vec<(i64, i64)>, Stats), RecordsError>
where
    F: FnMut(&str, &str, u32) -> Result<Value, String>,
{
    if end <= begin {
        return Err(RecordsError::BadRange);
    }
    let mut pending = vec![(begin, end)];
    let mut found = std::collections::BTreeSet::new();
    let mut st = Stats::default();
    while let Some((l, r)) = pending.pop() {
        let secs = r - l;
        if secs > 86_400 {
            let mid = l + 86_400;
            pending.push((mid, r));
            pending.push((l, mid));
            continue;
        }
        if st.queries >= MAX_QUERIES {
            return Err(RecordsError::QueryBudget);
        }
        let resp = fetch(&iso(l), &iso(r), PAGE_SIZE).map_err(RecordsError::Fetch)?;
        st.queries += 1;
        let (recs, incomplete) = index_records(&resp)?;
        if recs.len() >= PAGE_SIZE as usize || incomplete {
            if secs <= 1 {
                return Err(RecordsError::SaturatedAtOneSecond);
            }
            let mid = l + secs / 2;
            pending.push((mid, r));
            pending.push((l, mid));
            st.splits += 1;
            continue;
        }
        for rec in &recs {
            let (s, e) = interval(rec)?;
            let (s, e) = (s.max(begin), e.min(end));
            if s < e {
                found.insert((s, e));
            }
            if found.len() > MAX_RECORDS {
                return Err(RecordsError::RecordBudget);
            }
        }
    }
    Ok((found.into_iter().collect(), st))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn b64(b: &[u8]) -> String {
        const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut s = String::new();
        for c in b.chunks(3) {
            let n = c
                .iter()
                .enumerate()
                .fold(0u32, |a, (i, &x)| a | (x as u32) << (16 - 8 * i));
            for i in 0..4 {
                s.push(if i <= c.len() {
                    A[(n >> (18 - 6 * i) & 63) as usize] as char
                } else {
                    '='
                });
            }
        }
        s
    }

    fn packed(v: &Value, pad: usize) -> String {
        let mut z = miniz_oxide::deflate::compress_to_vec_zlib(v.to_string().as_bytes(), 6);
        z.extend(std::iter::repeat_n(0, pad));
        b64(&z)
    }

    #[test]
    fn payload_decoding() {
        let list = json!([{"B": 1, "E": 2}]);
        assert_eq!(
            decode_payload(&packed(&list, 31)).unwrap(),
            list.as_array().unwrap().clone()
        );
        let mut z = miniz_oxide::deflate::compress_to_vec_zlib(b"[]", 6);
        z.push(7);
        assert_eq!(
            decode_payload(&b64(&z)),
            Err(RecordsError::BadPayload),
            "non-zero trailer"
        );
        assert_eq!(
            decode_payload(&packed(&json!({"a": 1}), 0)),
            Err(RecordsError::BadPayload)
        );
        assert_eq!(decode_payload("!!"), Err(RecordsError::BadPayload));
        assert_eq!(
            decode_payload(&b64(b"\x78\x9c\x01")),
            Err(RecordsError::BadPayload),
            "truncated"
        );
        let bomb = vec![b' '; MAX_INFLATE + 10];
        assert_eq!(
            decode_payload(&b64(&miniz_oxide::deflate::compress_to_vec_zlib(&bomb, 9))),
            Err(RecordsError::BadPayload)
        );
    }

    #[test]
    fn index_shapes() {
        let (r, inc) =
            index_records(&json!({"meta": {"code": 200}, "records": [{"B": 1}], "isFinished": 0}))
                .unwrap();
        assert_eq!((r.len(), inc), (1, true));
        let (r, inc) =
            index_records(&json!({"files": packed(&json!([1, 2]), 0), "isFinished": true}))
                .unwrap();
        assert_eq!((r.len(), inc), (2, false));
        assert!(index_records(&json!({"meta": {}})).is_err());
        assert!(index_records(&json!({"records": null})).is_err());
    }

    #[test]
    fn record_time_formats() {
        let t = 1_700_000_000;
        for v in [
            json!(t),
            json!(t * 1000),
            json!("1700000000000"),
            json!("20231114T221320Z"),
            json!("2023-11-14T22:13:20"),
            json!("2023-11-14 22:13:20"),
        ] {
            assert_eq!(record_time(&v), Some(t), "{v}");
        }
        for v in [
            json!("2023-13-14T22:13:20"),
            json!("yesterday"),
            json!(null),
            json!("20231114T221320"),
        ] {
            assert_eq!(record_time(&v), None, "{v}");
        }
        assert_eq!(iso(t), "2023-11-14T22:13:20");
    }

    /// A 19- or 20-byte time string with a multi-byte character used to panic on the
    /// `&s[4..5]` slice because the cut fell inside the character.
    #[test]
    fn record_time_rejects_non_ascii_without_panicking() {
        for s in [
            "2023\u{e9}11-14T22:13:20",
            "2023-1\u{e9}-14T22:13:20",
            "2023-11-14T22\u{e9}13:20",
            "2023-11-14T22:13:2\u{e9}",
            "\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}",
        ] {
            assert_eq!(record_time(&json!(s)), None, "{s}");
        }
    }

    #[test]
    fn splits_saturated_and_multi_day_windows() {
        let day = 86_400;
        let begin = 1_700_006_400 - 1_700_006_400 % day;
        let end = begin + day + 3600;
        let mut calls = Vec::new();
        let (recs, st) = query(
            |a: &str, b: &str, size| {
                calls.push((a.to_string(), b.to_string()));
                // The first full-day window is saturated; its halves fit.
                if a.ends_with("T00:00:00") && b.ends_with("T00:00:00") {
                    return Ok(json!({"records": vec![json!({"B": 0, "E": 1}); size as usize]}));
                }
                let l = record_time(&json!(a)).unwrap();
                Ok(json!({"meta": {"code": 200}, "isFinished": 1,
                          "records": [{"begin": l - 10, "end": l + 60}, {"startTime": iso(l + 100), "stopTime": iso(l + 160)}]}))
            },
            begin,
            end,
        )
        .unwrap();
        assert_eq!(
            st,
            Stats {
                queries: 4,
                splits: 1
            }
        );
        assert_eq!(calls[0], (iso(begin), iso(begin + day)));
        assert_eq!(calls[1], (iso(begin), iso(begin + day / 2)));
        assert_eq!(calls[3], (iso(begin + day), iso(end)));
        assert_eq!(recs[0], (begin, begin + 60), "clipped to the range");
        assert_eq!(recs.len(), 6);
        assert!(recs.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn failures_are_errors_not_partial_results() {
        let full = |_: &str, _: &str, s: u32| {
            Ok(json!({"records": vec![json!({"B": 0, "E": 1}); s as usize]}))
        };
        assert_eq!(
            query(full, 0, 1).unwrap_err(),
            RecordsError::SaturatedAtOneSecond
        );
        assert_eq!(
            query(full, 0, 86_400).unwrap_err(),
            RecordsError::SaturatedAtOneSecond,
            "depth-first reaches 1 s first"
        );
        let dense = |a: &str, b: &str, s: u32| {
            let n = if record_time(&json!(b)).unwrap() - record_time(&json!(a)).unwrap() > 1 {
                s as usize
            } else {
                0
            };
            Ok(json!({"records": vec![json!({"B": 0, "E": 1}); n]}))
        };
        assert_eq!(
            query(dense, 0, 86_400).unwrap_err(),
            RecordsError::QueryBudget
        );
        assert_eq!(
            query(|_: &str, _: &str, _| Err("x".into()), 0, 10).unwrap_err(),
            RecordsError::Fetch("x".into())
        );
        assert_eq!(
            query(|_: &str, _: &str, _| Ok(json!([{"B": 5, "E": 5}])), 0, 10).unwrap_err(),
            RecordsError::BadRecord
        );
        assert_eq!(
            query(|_: &str, _: &str, _| Ok(json!([])), 10, 10).unwrap_err(),
            RecordsError::BadRange
        );
    }
}
