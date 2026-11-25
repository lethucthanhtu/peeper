//! A stand-in for `ezviz-cas.exe`, run as `camdeck-bridge-ezviz --fake-helper <live|playback|
//! search> ...`. It is what `--fake` mode and the tests spawn, so the whole media path
//! (spawn, stdin request, pipe records, exit codes, supervision) runs without the EZVIZ cloud.
//!
//! It follows the helper contract of `helpers/ezviz-cas/src/bridge.rs`: one JSON line on
//! stdin (64 KiB max), then the helper is a named-pipe client (10 s connect retry) that writes
//! bridge-protocol section 7.3 records. Exit 0 is a clean end, non-zero an error with fixed
//! text on stderr. It reads no environment variables: the fixture drives its behaviour through
//! the camera serial.
//!
//! | serial          | behaviour                                              |
//! |-----------------|--------------------------------------------------------|
//! | [`CRASH_SERIAL`]   | exits 3 after [`CRASH_AFTER_RECORDS`] records       |
//! | [`OFFLINE_SERIAL`] | exits 4 at once, stderr says the camera is offline  |
//! | [`BAD_KEY_SERIAL`] | exits 5 unless `key == FAKE_VERIFY_CODE`            |
//! | anything else      | streams until the pipe reader goes away             |
//!
//! The Config record carries an SEI NAL whose text echoes what the helper was asked for
//! (`stream=`, `cmd=`, the last four characters of the session id, `begin=`, `end=`), so a
//! test can see that the main/sub choice and the range reached the helper. The full session id
//! is never echoed.

use std::fs::OpenOptions;
use std::io::{self, BufRead, Read, Write};
use std::thread::sleep;
use std::time::{Duration, Instant};

use serde_json::Value;

/// A camera serial that makes the helper crash after [`CRASH_AFTER_RECORDS`] records.
pub const CRASH_SERIAL: &str = "FAKECRASH001";
/// A camera serial that makes the helper fail at once with an "offline" reason.
pub const OFFLINE_SERIAL: &str = "FAKEOFFLINE01";
/// A camera serial that requires [`FAKE_VERIFY_CODE`] as the encryption key, else exits 5.
pub const BAD_KEY_SERIAL: &str = "FAKEENCKEY01";
/// The verification code accepted for [`BAD_KEY_SERIAL`].
pub const FAKE_VERIFY_CODE: &str = "FAKE-CODE-123";
/// Records written before the crash serial dies: Config, the IDR access unit and one P frame.
pub const CRASH_AFTER_RECORDS: usize = 3;

/// Record types of section 7.3.
const T_H264: u8 = 1;
const T_CONFIG: u8 = 3;
const T_END: u8 = 255;

/// Largest accepted stdin request line (the real helper's limit).
const MAX_REQUEST: u64 = 64 * 1024;
/// How long the pipe connect is retried (the real helper's limit).
const CONNECT_FOR: Duration = Duration::from_secs(10);
/// Time between P frames.
const FRAME_EVERY: Duration = Duration::from_millis(20);
/// A live stream with nobody reading ends by itself after this long.
const LIVE_LIMIT: Duration = Duration::from_secs(300);
/// P frames a playback range holds.
const PLAYBACK_FRAMES: u32 = 6;

const SPS: &[u8] = &[0, 0, 0, 1, 0x67, 0x42, 0x00, 0x1f, 0xe9, 0x40, 0x50];
const PPS: &[u8] = &[0, 0, 0, 1, 0x68, 0xce, 0x38, 0x80];
const IDR: &[u8] = &[0, 0, 0, 1, 0x65, 0x88, 0x84, 0x00, 0x10, 0xff];
const P_SLICE: &[u8] = &[0, 0, 0, 1, 0x41, 0x9a, 0x24, 0x6c, 0x00];

/// What the helper was asked for on stdin.
struct Request {
    serial: String,
    stream: u8,
    session_tail: String,
    key: Option<String>,
    pipe: Option<String>,
}

/// The request line, parsed with the real helper's rules: `api_host`, `session_id`,
/// `feature_code` and `serial` are required and non-empty; `stream` is 1 or 2.
fn parse_request(line: &str) -> Result<Request, String> {
    let v: Value = serde_json::from_str(line).map_err(|_| "request is not JSON".to_string())?;
    let s = |k: &str| v.get(k).and_then(Value::as_str).filter(|s| !s.is_empty());
    let req = |k: &str| s(k).ok_or_else(|| format!("bad request: {k}"));
    req("api_host")?;
    let session = req("session_id")?;
    req("feature_code")?;
    let serial = req("serial")?.to_string();
    let stream = match v.get("stream") {
        None => 1,
        Some(x) => match x.as_u64() {
            Some(n @ (1 | 2)) => n as u8,
            _ => return Err("bad request: stream".into()),
        },
    };
    let tail: Vec<char> = session.chars().rev().take(4).collect();
    Ok(Request {
        serial,
        stream,
        session_tail: tail.into_iter().rev().collect(),
        key: s("key").map(str::to_string),
        pipe: s("pipe").map(str::to_string),
    })
}

/// `--begin UNIX --end UNIX` with `begin < end`.
fn parse_range(rest: &[String]) -> Result<(i64, i64), String> {
    let (mut begin, mut end) = (None, None);
    let mut it = rest.iter();
    while let Some(a) = it.next() {
        let v = it.next().and_then(|s| s.parse::<i64>().ok());
        match a.as_str() {
            "--begin" => begin = Some(v.ok_or("--begin needs a unix time")?),
            "--end" => end = Some(v.ok_or("--end needs a unix time")?),
            o => return Err(format!("unknown option {o}")),
        }
    }
    match (begin, end) {
        (Some(b), Some(e)) if b >= 0 && e > b => Ok((b, e)),
        _ => Err("need --begin < --end".into()),
    }
}

/// One section 7.3 record: `[u32 len LE][u8 type][u64 pts_us LE][payload]`, with `len`
/// counting the type, the pts and the payload.
pub fn record(kind: u8, pts_us: u64, payload: &[u8]) -> Vec<u8> {
    let len = (1 + 8 + payload.len()) as u32;
    let mut out = Vec::with_capacity(4 + len as usize);
    out.extend_from_slice(&len.to_le_bytes());
    out.push(kind);
    out.extend_from_slice(&pts_us.to_le_bytes());
    out.extend_from_slice(payload);
    out
}

/// An SEI user-data NAL (type 6) carrying `text`. The text stays under 200 bytes and is plain
/// ASCII, so it cannot contain a start code.
fn sei(text: &str) -> Vec<u8> {
    let text = &text.as_bytes()[..text.len().min(200)];
    let mut n = vec![0, 0, 0, 1, 0x06, 0x05, (16 + text.len()) as u8];
    n.extend_from_slice(&[0xCA; 16]);
    n.extend_from_slice(text);
    n.push(0x80);
    n
}

fn config_payload(echo: &str) -> Vec<u8> {
    let mut p = SPS.to_vec();
    p.extend_from_slice(PPS);
    p.extend_from_slice(&sei(echo));
    p
}

fn idr_payload() -> Vec<u8> {
    let mut p = SPS.to_vec();
    p.extend_from_slice(PPS);
    p.extend_from_slice(IDR);
    p
}

/// Opens the pipe as a client, retrying while it does not exist (2) or is busy (231), like
/// the real helper.
fn connect_pipe(name: &str) -> io::Result<std::fs::File> {
    if !name.starts_with(r"\\.\pipe\") {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let started = Instant::now();
    loop {
        match OpenOptions::new().write(true).open(name) {
            Ok(f) => return Ok(f),
            Err(e)
                if matches!(e.raw_os_error(), Some(2 | 231)) && started.elapsed() < CONNECT_FOR =>
            {
                sleep(Duration::from_millis(25));
            }
            Err(e) => return Err(e),
        }
    }
}

fn read_request() -> Result<Request, String> {
    let mut line = String::new();
    io::stdin()
        .lock()
        .take(MAX_REQUEST)
        .read_line(&mut line)
        .map_err(|_| "reading the request failed".to_string())?;
    parse_request(line.trim())
}

/// The scripted `search` answer for `[begin, end]`: one record that starts before the range,
/// one inside it, one that runs past its end and one wholly after it. The bridge clips them.
fn search_json(begin: i64, end: i64) -> String {
    let span = end - begin;
    let recs = [
        (begin - 600, begin + span / 10),
        (begin + span / 3, begin + span / 2),
        (end - span / 10, end + 600),
        (end + 3600, end + 4200),
    ];
    serde_json::json!({ "records": recs, "queries": 1, "splits": 0 }).to_string()
}

/// Runs the fake helper with the helper's own argv (`live`, `playback --begin B --end E` or
/// `search --begin B --end E`). Returns the process exit code.
pub fn run(args: &[String]) -> i32 {
    // The real helper prints a diagnostic line first and its error last, like this.
    eprintln!("[ezviz-cas] integrity 0x2000");
    match run_inner(args) {
        Ok(()) => 0,
        Err((code, msg)) => {
            eprintln!("error: {msg}");
            code
        }
    }
}

fn run_inner(args: &[String]) -> Result<(), (i32, String)> {
    let usage = |m: &str| (2, m.to_string());
    let cmd = args.first().map(String::as_str).unwrap_or("");
    let range = match cmd {
        "live" => None,
        "playback" | "search" => Some(parse_range(&args[1..]).map_err(|e| usage(&e))?),
        _ => return Err(usage("usage: live | playback | search")),
    };
    let req = read_request().map_err(|e| usage(&e))?;

    if req.serial == OFFLINE_SERIAL {
        return Err((4, "camera offline (fake)".into()));
    }
    if req.serial == BAD_KEY_SERIAL && req.key.as_deref() != Some(FAKE_VERIFY_CODE) {
        return Err((5, "encryption key wrong or missing".into()));
    }
    if cmd == "search" {
        let (b, e) = range.ok_or_else(|| usage("no range"))?;
        println!("{}", search_json(b, e));
        return Ok(());
    }

    let mut echo = format!(
        "camdeck-fake stream={} cmd={cmd} sid={}",
        req.stream, req.session_tail
    );
    if let Some((b, e)) = range {
        echo.push_str(&format!(" begin={b} end={e}"));
    }
    let name = req
        .pipe
        .as_deref()
        .ok_or_else(|| usage("bad request: pipe"))?;
    let mut pipe = connect_pipe(name).map_err(|_| (1, "pipe connect failed".to_string()))?;
    let crash = req.serial == CRASH_SERIAL;
    let mut written = 0usize;
    // A write error means the reader closed the pipe: the normal way to stop, exit 0.
    let mut put = |rec: Vec<u8>| -> Result<usize, ()> {
        pipe.write_all(&rec).map_err(|_| ())?;
        written += 1;
        Ok(written)
    };
    macro_rules! emit {
        ($rec:expr, $pts_us:expr) => {{
            let Ok(count) = put($rec) else {
                return Ok(());
            };
            if let Some((b, _)) = range {
                let ts = b + ($pts_us / 1_000_000) as i64;
                println!("progress {ts}");
                let _ = io::stdout().flush();
            }
            if crash && count >= CRASH_AFTER_RECORDS {
                return Err((3, "fake crash".into()));
            }
        }};
    }

    emit!(record(T_CONFIG, 0, &config_payload(&echo)), 0);
    emit!(record(T_H264, 0, &idr_payload()), 0);
    let started = Instant::now();
    let mut pts = 0u64;
    let mut frames = 0u32;
    loop {
        sleep(FRAME_EVERY);
        pts += if range.is_some() {
            5_000_000
        } else {
            FRAME_EVERY.as_micros() as u64
        };
        frames += 1;
        emit!(record(T_H264, pts, P_SLICE), pts);
        if range.is_some() && frames >= PLAYBACK_FRAMES {
            emit!(record(T_END, pts, &[]), pts);
            return Ok(());
        }
        if started.elapsed() > LIVE_LIMIT {
            return Ok(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = r#"{"api_host":"h","session_id":"SESSION-ABCD","feature_code":"f","serial":"S1","stream":2,"pipe":"\\\\.\\pipe\\camdeck-x"}"#;

    #[test]
    fn request_follows_the_real_helper_rules() {
        let r = parse_request(GOOD).unwrap();
        assert_eq!((r.serial.as_str(), r.stream), ("S1", 2));
        assert_eq!(r.session_tail, "ABCD");
        assert_eq!(r.pipe.as_deref(), Some(r"\\.\pipe\camdeck-x"));
        assert!(parse_request("nope").is_err());
        for missing in ["api_host", "session_id", "feature_code", "serial"] {
            let mut v: Value = serde_json::from_str(GOOD).unwrap();
            v.as_object_mut().unwrap().remove(missing);
            assert!(parse_request(&v.to_string()).is_err(), "{missing}");
        }
        for bad in ["0", "3", "\"1\"", "null"] {
            let line = GOOD.replace("\"stream\":2", &format!("\"stream\":{bad}"));
            assert!(parse_request(&line).is_err(), "stream {bad}");
        }
        let d = GOOD.replace(",\"stream\":2", "");
        assert_eq!(parse_request(&d).unwrap().stream, 1);
    }

    #[test]
    fn range_needs_begin_before_end() {
        let v = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            parse_range(&v(&["--begin", "10", "--end", "20"])).unwrap(),
            (10, 20)
        );
        assert!(parse_range(&v(&["--begin", "20", "--end", "10"])).is_err());
        assert!(parse_range(&v(&["--begin", "10"])).is_err());
    }

    #[test]
    fn records_are_length_prefixed() {
        let r = record(T_H264, 5, b"abc");
        assert_eq!(u32::from_le_bytes(r[..4].try_into().unwrap()), 12);
        assert_eq!(r[4], T_H264);
        assert_eq!(u64::from_le_bytes(r[5..13].try_into().unwrap()), 5);
        assert_eq!(&r[13..], b"abc");
        assert_eq!(record(T_END, 0, &[]).len(), 13);
    }

    #[test]
    fn config_echoes_the_request_but_not_the_session() {
        let p = config_payload("camdeck-fake stream=2 cmd=live sid=ABCD");
        let text = String::from_utf8_lossy(&p);
        assert!(text.contains("stream=2") && text.contains("sid=ABCD"));
        assert!(p.starts_with(SPS));
    }

    #[test]
    fn search_answer_overlaps_the_range_edges() {
        let v: Value = serde_json::from_str(&search_json(1000, 2000)).unwrap();
        let recs = v["records"].as_array().unwrap();
        assert_eq!(recs.len(), 4);
        assert!(recs[0][0].as_i64().unwrap() < 1000);
        assert!(recs[2][1].as_i64().unwrap() > 2000);
        assert!(recs[3][0].as_i64().unwrap() > 2000);
    }

    #[test]
    fn pipe_name_must_be_a_pipe() {
        assert!(connect_pipe(r"C:\temp\x").is_err());
    }

    #[test]
    fn parse_request_accepts_optional_key() {
        assert_eq!(parse_request(GOOD).unwrap().key, None);
        let with_key = GOOD.replace(
            "\"stream\":2",
            &format!("\"stream\":2,\"key\":\"{FAKE_VERIFY_CODE}\""),
        );
        assert_eq!(
            parse_request(&with_key).unwrap().key.as_deref(),
            Some(FAKE_VERIFY_CODE)
        );
        let empty_key = GOOD.replace("\"stream\":2", "\"stream\":2,\"key\":\"\"");
        assert_eq!(parse_request(&empty_key).unwrap().key, None);
    }
}
