//! Non-interactive subcommands for the bridge: `live`, `playback`, `search`.
//!
//! The bridge passes the session on stdin as ONE JSON line, never on the command line (argv is
//! visible to every process of the user):
//!
//! ```json
//! {"api_host": "...", "session_id": "...", "feature_code": "...", "serial": "...",
//!  "channel": 1, "stream": 1, "key": "<encryptkey, optional>", "pipe": "\\\\.\\pipe\\camdeck-..."}
//! ```
//!
//! `stream` is the live quality, integer 1 = main (default) or 2 = sub; anything else is a bad
//! request. Playback always uses 1.
//!
//! - `live` writes §7.3 records to `pipe` (or stdout) until the stream ends or the pipe closes.
//!   With a `pipe`, nothing goes to stdout; the process exits 0 when the pipe reader closes.
//! - `playback --begin UNIX --end UNIX` does the same for an SD-card range. Seek is a new
//!   `playback` with a new range, and stop means closing the pipe or ending the process, as the
//!   VTM protocol has no in-stream seek (docs/recon/ezviz-netstream-re.md §VTM).
//! - `search --begin UNIX --end UNIX` prints `{"records":[[begin,end],...],"queries":n}`.
//!
//! Errors go to stderr as fixed text; the exit code is 0 on a clean end.

use std::io::{self, BufRead, Read, Write};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::Value;

use crate::cloud::{
    Cloud, Resource, Session, VtmServer, b64url_decode, live_url, playback_url, vtm_time,
};
use crate::crypto::StreamKey;
use crate::https::WinHttp;
use crate::redact::Secret;
use crate::stream::{Crypt, Pipeline};
use crate::vtm::{self, Event};

/// Largest accepted stdin request line.
const MAX_REQUEST: usize = 64 * 1024;

pub struct Request {
    pub session: Session,
    pub feature_code: String,
    pub serial: String,
    pub channel: u32,
    /// Live quality: 1 = main, 2 = sub.
    pub stream: u8,
    pub key: Option<Secret>,
    pub pipe: Option<String>,
    /// Debug builds only: stream from this `ysproto://` URL without asking the cloud, so tests
    /// can run the real helper offline against a local VTM server.
    #[cfg(debug_assertions)]
    pub vtm_url: Option<Secret>,
}

impl Request {
    pub fn parse(line: &str) -> Result<Self, &'static str> {
        let v: Value = serde_json::from_str(line).map_err(|_| "request is not JSON")?;
        let s = |k: &str| v.get(k).and_then(Value::as_str).filter(|s| !s.is_empty());
        let req = |k: &'static str| s(k).ok_or(k);
        Ok(Self {
            session: Session {
                api_host: req("api_host")?.to_string(),
                session_id: Secret::new(req("session_id")?),
                rf_session_id: Secret::new(s("rf_session_id").unwrap_or("")),
            },
            feature_code: req("feature_code")?.to_string(),
            serial: req("serial")?.to_string(),
            channel: v
                .get("channel")
                .and_then(Value::as_u64)
                .and_then(|c| u32::try_from(c).ok())
                .unwrap_or(1),
            stream: match v.get("stream") {
                None => 1,
                Some(x) => match x.as_u64() {
                    Some(n @ (1 | 2)) => n as u8,
                    _ => return Err("stream"),
                },
            },
            key: s("key").map(Secret::new),
            pipe: s("pipe").map(str::to_string),
            #[cfg(debug_assertions)]
            vtm_url: s("vtm_url").map(Secret::new),
        })
    }
}

pub struct Range {
    pub begin: i64,
    pub end: i64,
}

pub fn parse_range(rest: &[String]) -> Result<Range, String> {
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
        (Some(begin), Some(end)) if begin >= 0 && end > begin => Ok(Range { begin, end }),
        _ => Err("need --begin < --end".into()),
    }
}

/// `{"records":[[b,e],...],"queries":n,"splits":n}`.
pub fn records_json(recs: &[(i64, i64)], queries: u32, splits: u32) -> String {
    serde_json::json!({ "records": recs, "queries": queries, "splits": splits }).to_string()
}

fn read_request() -> Result<Request, String> {
    let mut line = String::new();
    io::stdin()
        .lock()
        .take(MAX_REQUEST as u64)
        .read_line(&mut line)
        .map_err(|_| "reading the request failed")?;
    let r = Request::parse(line.trim()).map_err(|k| format!("bad request: {k}"));
    crate::console::wipe(&mut line);
    r
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn cloud_err(step: &str, e: crate::cloud::CloudError) -> String {
    match e.code {
        Some(c) => format!("{step}: {} ({c})", e.reason),
        None => format!("{step}: {}", e.reason),
    }
}

pub fn run(cmd: &str, rest: &[String]) -> Result<(), String> {
    let range = match cmd {
        "live" => None,
        _ => Some(parse_range(rest)?),
    };
    let req = read_request()?;
    let http = WinHttp;
    let cloud = Cloud::with_session(&http, req.feature_code.clone(), &req.session);

    if cmd == "search" {
        let r = range.ok_or("no range")?;
        let (recs, st) = crate::records::query(
            |a, b, size| {
                cloud
                    .search_records_v2(&req.serial, req.channel, a, b, size)
                    .map_err(|e| e.reason.to_string())
            },
            r.begin,
            r.end,
        )
        .map_err(|e| format!("search: {e}"))?;
        println!("{}", records_json(&recs, st.queries, st.splits));
        return Ok(());
    }

    #[cfg(debug_assertions)]
    if let Some(url) = &req.vtm_url {
        let key = req.key.as_ref();
        return pump(
            vtm::Tcp::default(),
            open_out(&req)?,
            url,
            range.as_ref(),
            key,
        );
    }

    // The four cloud calls do not depend on each other: run them side by side, so the slowest
    // round trip, not their sum, is what the first frame waits for.
    let started = Instant::now();
    let (pl, vtm_info, tokens, key) = std::thread::scope(|sc| {
        let pl = sc.spawn(|| timed("pagelist", || cloud.page_list()));
        let vi = sc.spawn(|| timed("vtm_info", || cloud.vtm_info(&req.serial, req.channel)));
        let tk = sc.spawn(|| timed("token", || cloud.vtdu_tokens()));
        let key = match req.key.clone() {
            Some(k) => Ok(k),
            None => timed("encrypt_key", || cloud.encrypt_key(&req.serial)),
        };
        let pl = pl.join().map_err(|_| "cloud call failed")?;
        let vi = vi.join().map_err(|_| "cloud call failed")?;
        let tk = tk.join().map_err(|_| "cloud call failed")?;
        Ok::<_, &str>((pl, vi, tk, key))
    })?;
    stage("cloud", started);
    let pl = pl.map_err(|e| cloud_err("pagelist", e))?;
    let res: Resource = pl
        .find(&req.serial, Some(req.channel))
        .cloned()
        .ok_or("camera not on this account")?;
    // The app's current VTM first; the pagelist copy only when that call fails.
    let mut server: VtmServer = match vtm_info {
        Ok(v) => v,
        Err(_) => pl
            .vtm_for(&res.resource_id)
            .cloned()
            .ok_or("no VTM server")?,
    };
    let token = tokens
        .map_err(|e| cloud_err("vtdutoken2", e))?
        .into_iter()
        .next()
        .ok_or("no VTDU token")?;
    // A failed key lookup is not fatal (most cameras stream unencrypted), but its stage and
    // code are kept so an encrypted stream can say why it has no key.
    let (key, key_err) = match key {
        Ok(k) => (Some(k), None),
        Err(e) => (None, Some(cloud_err("encryptkey", e))),
    };
    let out = open_out(&req)?;
    let client = start_retrying(
        |attempt| {
            if attempt > 0
                && let Ok(v) = timed("vtm_info", || cloud.vtm_info(&req.serial, req.channel))
            {
                server = v;
            }
            let url = match &range {
                None => live_url(
                    &server,
                    &res,
                    &token,
                    live_stream_for(req.stream, attempt),
                    now_ms(),
                ),
                Some(r) => playback_url(
                    &server,
                    &res,
                    &token,
                    &vtm_time(r.begin),
                    &vtm_time(r.end),
                    None,
                    now_ms(),
                ),
            };
            (vtm::Tcp::default(), url)
        },
        range.is_some(),
        RETRY_PAUSE,
    )?;
    stream(client, out, range.as_ref(), key.as_ref(), Some(started))
        .map_err(|e| with_key_error(e, key_err.as_deref()))
}

/// How often a start the VTM answered 5404 (camera asleep or not yet registered) or 5405
/// (signalling timeout) is tried again, and the pause before each try (pyEzvizApi waits 2 s).
const START_RETRIES: u32 = 2;
const RETRY_PAUSE: Duration = Duration::from_secs(2);
const RETRY_CODES: [i64; 2] = [5404, 5405];

/// The live stream to ask for on try `n` of [`start_retrying`]. Some cameras answer 5404 to
/// the sub stream through the relay while the main stream plays (playback, which always asks
/// for stream 1, works on them), so a retried sub-stream start falls back to the main stream.
fn live_stream_for(requested: u8, n: u32) -> u8 {
    if requested == 2 && n > 0 {
        1
    } else {
        requested
    }
}

/// The stage names a `[ezviz-cas] stage` line can carry; nothing else (no serial, host or
/// token) is ever printed on it. The bridge accepts only these names.
pub const STAGES: [&str; 7] = [
    "cloud",
    "pagelist",
    "vtm_info",
    "token",
    "encrypt_key",
    "vtm_start",
    "first_packet",
];

/// The stage timing line for stderr: a fixed name from [`STAGES`] and milliseconds.
fn stage_line(name: &'static str, ms: u128) -> String {
    debug_assert!(STAGES.contains(&name));
    format!("[ezviz-cas] stage {name} {ms}ms")
}

fn stage(name: &'static str, since: Instant) {
    eprintln!("{}", stage_line(name, since.elapsed().as_millis()));
}

fn timed<R>(name: &'static str, f: impl FnOnce() -> R) -> R {
    let t = Instant::now();
    let r = f();
    stage(name, t);
    r
}

/// The fixed text for a VTM `STREAMINFO_RSP` failure; the code stays in brackets so the bridge
/// can tell a final answer (it does not respawn on those) from a broken connection.
pub fn stream_info_reason(code: i64) -> String {
    let what = match code {
        5404 => "camera offline or asleep",
        5405 => "camera did not answer in time",
        5406 | 5411 => "stream token rejected",
        5409 => "camera privacy mode is on",
        5416 | 5503 | 5504 | 5546 => "too many viewers on this camera",
        5400 | 5403 | 5407 => "stream request rejected",
        _ => return format!("vtm: stream info result {code}"),
    };
    format!("vtm: {what} ({code})")
}

fn vtm_error(e: vtm::VtmError) -> String {
    match e {
        vtm::VtmError::StreamInfo(c) => stream_info_reason(c),
        e => e.to_string(),
    }
}

/// Connects to the VTM and asks for the stream; on success the client is ready to read.
fn start<K: vtm::Connector>(
    connector: K,
    url: &Secret,
    playback: bool,
) -> Result<vtm::Client<K>, vtm::VtmError> {
    let mut client = vtm::Client::new(connector, playback);
    let result = client.start(url, None, Duration::from_secs(10))?.result;
    if result != 0 {
        return Err(vtm::VtmError::StreamInfo(result));
    }
    Ok(client)
}

/// [`start`] with up to [`START_RETRIES`] more tries after a 5404 or 5405, `pause` apart.
/// `attempt(n)` gives the connector and URL for try `n` (from 0), so it can refresh the VTM.
fn start_retrying<K: vtm::Connector>(
    mut attempt: impl FnMut(u32) -> (K, Secret),
    playback: bool,
    pause: Duration,
) -> Result<vtm::Client<K>, String> {
    let mut n = 0;
    loop {
        let (connector, url) = attempt(n);
        match timed("vtm_start", || start(connector, &url, playback)) {
            Ok(c) => return Ok(c),
            Err(vtm::VtmError::StreamInfo(c)) if RETRY_CODES.contains(&c) && n < START_RETRIES => {
                n += 1;
                std::thread::sleep(pause);
            }
            Err(e) => return Err(vtm_error(e)),
        }
    }
}

/// Adds the failed key lookup to an encryption key error, so the bridge log shows its code.
fn with_key_error(e: String, key_err: Option<&str>) -> String {
    match key_err {
        Some(k) if e.starts_with("encryption key") => format!("{e} ({k})"),
        _ => e,
    }
}

fn open_out(req: &Request) -> Result<Box<dyn Write>, String> {
    Ok(match &req.pipe {
        Some(p) => Box::new(
            crate::sink::connect_pipe(p, Duration::from_secs(10))
                .map_err(|_| "pipe connect failed")?,
        ),
        None => Box::new(io::stdout()),
    })
}

/// Runs one VTM stream into `out` as §7.3 records. A write error means the reader (the
/// bridge) closed the pipe, which is the normal way to stop: it ends cleanly.
#[cfg(any(test, debug_assertions))]
fn pump<K: vtm::Connector>(
    connector: K,
    out: Box<dyn Write>,
    url: &Secret,
    range: Option<&Range>,
    key: Option<&Secret>,
) -> Result<(), String> {
    let client = start(connector, url, range.is_some()).map_err(vtm_error)?;
    stream(client, out, range, key, None)
}

/// Reads a started VTM stream into `out` until it ends or the reader goes away. With
/// `started`, the first media packet is timed from it.
fn stream<K: vtm::Connector>(
    mut client: vtm::Client<K>,
    out: Box<dyn Write>,
    range: Option<&Range>,
    key: Option<&Secret>,
    mut started: Option<Instant>,
) -> Result<(), String> {
    let info = client.info.clone().unwrap_or_default();
    let head = info.streamhead.as_deref().and_then(b64url_decode);
    let mut p = Pipeline::new(out, head.as_deref(), key.map(StreamKey::from_code));
    let mut last_reported_ts: Option<i64> = None;
    let r = loop {
        match client.next_event() {
            Ok(Event::Media(b)) => {
                if let Some(t) = started.take() {
                    stage("first_packet", t);
                }
                if p.push(&b).is_err() {
                    // The reader went away: that is how the bridge stops a stream.
                    client.close();
                    return Ok(());
                }
                if let Some(r) = range {
                    let ts = r.begin + (p.sink.stats.last_pts_us / 1_000_000) as i64;
                    if Some(ts) != last_reported_ts {
                        last_reported_ts = Some(ts);
                        println!("progress {ts}");
                        let _ = io::stdout().flush();
                    }
                }
                if p.crypt == Crypt::Undecidable {
                    client.close();
                    return Err("encryption key wrong or missing".into());
                }
            }
            Ok(Event::Idle) => {}
            Ok(Event::Eof) => break Ok(()),
            Err(e) => break Err(e.to_string()),
        }
    };
    client.close();
    let _ = p.finish();
    if r.is_ok() && p.dropped_pending > 0 && matches!(p.crypt, Crypt::Pending | Crypt::Undecidable)
    {
        return Err("encryption key wrong or missing".into());
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_parsing_keeps_secrets_out_of_debug() {
        let r = Request::parse(
            r#"{"api_host":"apiieu.ezvizlife.com","session_id":"sess-xyz","feature_code":"f","serial":"C1","channel":2,"key":"ABCDEF","pipe":"\\\\.\\pipe\\camdeck-1"}"#,
        )
        .unwrap();
        assert_eq!((r.serial.as_str(), r.channel), ("C1", 2));
        assert_eq!(r.pipe.as_deref(), Some(r"\\.\pipe\camdeck-1"));
        assert_eq!(r.key.as_ref().map(Secret::expose), Some("ABCDEF"));
        assert!(!format!("{:?}", r.session.session_id).contains("sess-xyz"));
        assert_eq!(
            Request::parse(r#"{"api_host":"a"}"#).err(),
            Some("session_id")
        );
        assert_eq!(
            Request::parse("not json").err(),
            Some("request is not JSON")
        );
        let d =
            Request::parse(r#"{"api_host":"a","session_id":"s","feature_code":"f","serial":"C"}"#)
                .unwrap();
        assert_eq!(
            (d.channel, d.key.is_none(), d.pipe.is_none()),
            (1, true, true)
        );
        assert_eq!(d.stream, 1, "main stream by default");
        assert!(d.vtm_url.is_none());
        let u = Request::parse(
            r#"{"api_host":"a","session_id":"s","feature_code":"f","serial":"C","vtm_url":"ysproto://127.0.0.1:1/live?ssn=TOKEN123"}"#,
        )
        .unwrap();
        assert!(!format!("{:?}", u.vtm_url).contains("TOKEN123"));
    }

    #[test]
    fn key_lookup_failure_is_named_only_on_key_errors() {
        let k = Some("encryptkey: denied (20002)");
        assert_eq!(
            with_key_error("encryption key wrong or missing".into(), k),
            "encryption key wrong or missing (encryptkey: denied (20002))"
        );
        assert_eq!(
            with_key_error("vtm: connect failed".into(), k),
            "vtm: connect failed"
        );
        assert_eq!(
            with_key_error("encryption key wrong or missing".into(), None),
            "encryption key wrong or missing"
        );
    }

    #[test]
    fn request_stream_is_one_or_two() {
        let with = |stream: &str| {
            Request::parse(&format!(
                r#"{{"api_host":"a","session_id":"s","feature_code":"f","serial":"C"{stream}}}"#
            ))
        };
        assert_eq!(with(r#","stream":1"#).unwrap().stream, 1);
        assert_eq!(with(r#","stream":2"#).unwrap().stream, 2);
        for bad in ["0", "3", "-1", "1.5", r#""2""#, "null", "true", "256"] {
            assert_eq!(
                with(&format!(r#","stream":{bad}"#)).err(),
                Some("stream"),
                "stream {bad}"
            );
        }
    }

    #[test]
    fn ranges_and_output() {
        let v = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let r = parse_range(&v(&["--begin", "100", "--end", "200"])).unwrap();
        assert_eq!((r.begin, r.end), (100, 200));
        assert!(parse_range(&v(&["--begin", "200", "--end", "100"])).is_err());
        assert!(parse_range(&v(&["--begin", "x", "--end", "100"])).is_err());
        assert!(parse_range(&v(&["--end", "100"])).is_err());
        assert_eq!(
            records_json(&[(1, 2)], 3, 0),
            r#"{"queries":3,"records":[[1,2]],"splits":0}"#
        );
    }

    use crate::framing::RecordType;
    use crate::stream::tests::{idr, p_frame, records, stream};
    use crate::vtm::fake::{FakeNet, rsp, timeout};
    use crate::vtm::{PLAYBACK_TRAILER, chan, code, decode_header, encode_packet};
    use std::cell::RefCell;
    use std::rc::Rc;

    /// Shared output buffer; `fail_after` turns it into a pipe whose reader went away.
    #[derive(Clone, Default)]
    struct Out {
        buf: Rc<RefCell<Vec<u8>>>,
        fail_after: Option<usize>,
    }

    impl Write for Out {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            if self
                .fail_after
                .is_some_and(|n| self.buf.borrow().len() >= n)
            {
                return Err(io::ErrorKind::BrokenPipe.into());
            }
            self.buf.borrow_mut().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    const URL: &str = "ysproto://vtm.example:8554/playback?dev=X&ssn=TOKEN123";

    /// STREAMINFO_RSP, then the PS stream in 700-byte media packets on `channel` with a
    /// server keepalive and an idle poll in between, then `tail`.
    fn server(channel: u8, aus: &[Vec<u8>], tail: &[u8]) -> FakeNet {
        let mut reads = vec![Ok(rsp(&[(4, "SSN")], 0)), timeout()];
        for (i, c) in stream(aus).chunks(700).enumerate() {
            reads.push(Ok(encode_packet(channel, 0x0100, i as u16, c)));
            if i == 1 {
                reads.push(Ok(encode_packet(
                    chan::MESSAGE,
                    code::KEEPALIVE_REQ,
                    0,
                    &[],
                )));
                reads.push(timeout());
            }
        }
        reads.push(Ok(tail.to_vec()));
        let mut net = FakeNet::default();
        net.scripts.push_back(reads);
        net
    }

    fn video(out: &Out) -> Vec<Vec<u8>> {
        records(&out.buf.borrow())
            .into_iter()
            .filter(|(t, _)| matches!(t, RecordType::H264 | RecordType::H265))
            .map(|(_, p)| p)
            .collect()
    }

    fn url() -> Secret {
        Secret::new(URL)
    }

    #[test]
    fn playback_pump_frames_every_au_and_ends_on_the_trailer() {
        let aus = vec![idr(), p_frame(), p_frame(), idr(), p_frame()];
        let out = Out::default();
        let net = server(chan::PLAYBACK, &aus, &PLAYBACK_TRAILER);
        let log = net.log.clone();
        let range = Range {
            begin: 100,
            end: 200,
        };
        pump(net, Box::new(out.clone()), &url(), Some(&range), None).unwrap();
        let v = video(&out);
        assert_eq!(v.len(), aus.len());
        for (got, want) in v.iter().zip(&aus) {
            assert!(got.ends_with(want), "AU payload mismatch");
        }
        // The client sent only STREAMINFO_REQ and the keepalive answer.
        let sent = log.borrow()[0].2.borrow().clone();
        let mut codes = Vec::new();
        let mut b = &sent[..];
        while b.len() >= 8 {
            let h = decode_header(b).unwrap();
            codes.push(h.code);
            b = &b[8 + h.len as usize..];
        }
        assert_eq!(codes, vec![code::STREAMINFO_REQ, code::KEEPALIVE_RSP]);
    }

    #[test]
    fn live_pump_ignores_playback_channel_and_ends_on_eof() {
        let aus = vec![idr(), p_frame()];
        let out = Out::default();
        let net = server(chan::PLAYBACK, &aus, &[]);
        pump(net, Box::new(out.clone()), &url(), None, None).unwrap();
        assert!(video(&out).is_empty());
    }

    #[test]
    fn closed_pipe_stops_cleanly_and_vtm_errors_are_reported() {
        let aus: Vec<_> = (0..20)
            .map(|i| if i % 5 == 0 { idr() } else { p_frame() })
            .collect();
        let out = Out {
            fail_after: Some(600),
            ..Out::default()
        };
        let net = server(chan::PLAYBACK, &aus, &PLAYBACK_TRAILER);
        let range = Range {
            begin: 100,
            end: 200,
        };
        pump(net, Box::new(out.clone()), &url(), Some(&range), None).unwrap();
        assert!(out.buf.borrow().len() < 2000);

        // Reader gone before the first record, live and playback alike: still a clean end.
        for playback in [false, true] {
            let out = Out {
                fail_after: Some(0),
                ..Out::default()
            };
            let ch = if playback {
                chan::PLAYBACK
            } else {
                chan::STREAM
            };
            let net = server(ch, &aus, &[]);
            let r = playback.then_some(&range);
            pump(net, Box::new(out.clone()), &url(), r, None).unwrap();
            assert!(out.buf.borrow().is_empty());
        }

        let net = server(chan::ENC_STREAM, &aus, &[]);
        let e = pump(net, Box::new(Out::default()), &url(), Some(&range), None).unwrap_err();
        assert!(!e.is_empty() && !e.contains("TOKEN123"), "{e}");

        let e = pump(
            FakeNet::default(),
            Box::new(Out::default()),
            &url(),
            Some(&range),
            None,
        )
        .unwrap_err();
        assert!(!e.contains("TOKEN123"), "{e}");
    }

    fn answering(result: u64) -> FakeNet {
        let mut net = FakeNet::default();
        net.scripts.push_back(vec![Ok(rsp(&[], result))]);
        net
    }

    #[test]
    fn vtm_result_codes_become_fixed_reasons() {
        let r = stream_info_reason(5404);
        assert_eq!(r, "vtm: camera offline or asleep (5404)");
        assert!(
            r.contains("offline"),
            "the bridge maps this to reason offline"
        );
        assert!(stream_info_reason(5409).contains("privacy"));
        assert!(stream_info_reason(5546).contains("(5546)"));
        assert_eq!(stream_info_reason(1234), "vtm: stream info result 1234");
        let e = pump(
            answering(5404),
            Box::new(Out::default()),
            &url(),
            None,
            None,
        )
        .unwrap_err();
        assert_eq!(e, "vtm: camera offline or asleep (5404)");
    }

    #[test]
    fn start_retries_an_asleep_camera_then_streams() {
        let mut tries = 0;
        let r = start_retrying(
            |n| {
                tries += 1;
                assert_eq!(n + 1, tries);
                if n < 2 {
                    (answering(5404), url())
                } else {
                    (server(chan::STREAM, &[idr()], &[]), url())
                }
            },
            false,
            Duration::ZERO,
        );
        assert!(r.is_ok());
        assert_eq!(tries, 3);
    }

    #[test]
    fn a_retried_sub_stream_start_falls_back_to_the_main_stream() {
        assert_eq!(live_stream_for(2, 0), 2);
        assert_eq!(live_stream_for(2, 1), 1);
        assert_eq!(live_stream_for(2, 2), 1);
        for n in 0..3 {
            assert_eq!(live_stream_for(1, n), 1, "main stays main");
        }
    }

    #[test]
    fn start_fails_fast_after_bounded_retries_or_on_a_final_code() {
        let mut tries = 0;
        let e = start_retrying(
            |_| {
                tries += 1;
                (answering(5404), url())
            },
            false,
            Duration::ZERO,
        )
        .err()
        .unwrap();
        assert_eq!(tries, 1 + START_RETRIES);
        assert_eq!(e, "vtm: camera offline or asleep (5404)");

        // Privacy mode, a bad token or a refused connection are not retried here.
        for (net, want) in [
            (answering(5409), "vtm: camera privacy mode is on (5409)"),
            (answering(5406), "vtm: stream token rejected (5406)"),
            (FakeNet::default(), "vtm: connect failed"),
        ] {
            let mut net = Some(net);
            let mut tries = 0;
            let e = start_retrying(
                |_| {
                    tries += 1;
                    (net.take().unwrap_or_default(), url())
                },
                false,
                Duration::ZERO,
            )
            .err()
            .unwrap();
            assert_eq!((tries, e.as_str()), (1, want));
        }
    }

    #[test]
    fn stage_lines_carry_a_fixed_name_and_milliseconds_only() {
        for name in STAGES {
            let line = stage_line(name, 1234);
            let rest = line.strip_prefix("[ezviz-cas] stage ").unwrap();
            let (n, ms) = rest.split_once(' ').unwrap();
            assert_eq!((n, ms), (name, "1234ms"));
            assert!(n.chars().all(|c| c.is_ascii_lowercase() || c == '_'), "{n}");
        }
    }

    #[test]
    fn encrypted_stream_with_missing_or_wrong_key_reports_encryption_key_error() {
        use crate::crypto::HeaderMode;

        let real_key = Secret::new("REALKEY1");
        let wrong_key = Secret::new("WRONGKEY");
        let encrypt_aus = |aus: &[Vec<u8>]| -> Vec<Vec<u8>> {
            let k = StreamKey::from_code(&real_key);
            aus.iter()
                .map(|a| {
                    let mut e = a.clone();
                    k.encrypt_video_au(&mut e, HeaderMode::Encrypted);
                    e
                })
                .collect()
        };

        // Short encrypted stream: EOF while still Pending with dropped video AUs.
        let short_enc = encrypt_aus(&[idr(), p_frame()]);
        let range = Range {
            begin: 100,
            end: 200,
        };
        for key in [None, Some(&wrong_key)] {
            let net = server(chan::PLAYBACK, &short_enc, &PLAYBACK_TRAILER);
            let e = pump(net, Box::new(Out::default()), &url(), Some(&range), key).unwrap_err();
            assert!(e.contains("encryption key"), "{e}");
            assert!(
                !e.contains("TOKEN123") && !e.contains("REALKEY1") && !e.contains("WRONGKEY"),
                "{e}"
            );
        }

        // Long encrypted stream (> 64 AUs): fails early as Undecidable before EOF.
        let long_clear: Vec<Vec<u8>> = (0..70)
            .map(|i| if i % 10 == 0 { idr() } else { p_frame() })
            .collect();
        let long_enc = encrypt_aus(&long_clear);
        let net = server(chan::STREAM, &long_enc, &[]);
        let e = pump(
            net,
            Box::new(Out::default()),
            &url(),
            None,
            Some(&wrong_key),
        )
        .unwrap_err();
        assert!(e.contains("encryption key"), "{e}");
        assert!(
            !e.contains("TOKEN123") && !e.contains("REALKEY1") && !e.contains("WRONGKEY"),
            "{e}"
        );

        // With the right key the encrypted stream decrypts cleanly.
        let out = Out::default();
        let net = server(chan::PLAYBACK, &short_enc, &PLAYBACK_TRAILER);
        pump(
            net,
            Box::new(out.clone()),
            &url(),
            Some(&range),
            Some(&real_key),
        )
        .unwrap();
        assert_eq!(video(&out).len(), 2);
    }
}
