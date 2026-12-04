//! Live and SD playback end to end: the bridge's JSON-RPC surface, the supervisor and a real
//! named pipe, with the bridge executable standing in for the media helper
//! (`--fake-helper`). Fake credentials only; nothing touches the EZVIZ cloud.

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test code")]
#![cfg(windows)]

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use camdeck_bridge::proto::codes::{INVALID_PARAMS, NOT_SUPPORTED};
use camdeck_bridge::proto::framing::{read_frame, write_frame};
use camdeck_bridge::proto::message::{Id, Message};
use camdeck_bridge::proto::methods as m;
use camdeck_bridge_ezviz::api::CloudApi;
use camdeck_bridge_ezviz::api::fake::{FakeApi, FakeDevice, FakeFixture};
use camdeck_bridge_ezviz::fake_helper::{CRASH_SERIAL, OFFLINE_SERIAL};
use camdeck_bridge_ezviz::rpc::{ServeOpts, serve};
use camdeck_bridge_ezviz::stream::HelperCmd;
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, BufReader, DuplexStream};
use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

const CAM: &str = "ezviz:FAKE0000001";
const CRASH_CAM: &str = "ezviz:FAKECRASH001";
const OFFLINE_CAM: &str = "ezviz:FAKEOFFLINE01";
const WAIT: Duration = Duration::from_secs(15);

/// 2025-01-01T00:00:00Z.
const T0: i64 = 1_735_689_600;
const FROM: &str = "2025-01-01T00:00:00Z";
const TO: &str = "2025-01-01T01:00:00Z";

type RpcResult = Result<Value, (i32, String)>;

struct Client<W, R> {
    w: W,
    r: BufReader<R>,
    next: i64,
    notes: Vec<(String, Value)>,
}

impl<W: AsyncWrite + Unpin, R: AsyncRead + Unpin> Client<W, R> {
    fn new(w: W, r: R) -> Self {
        Client {
            w,
            r: BufReader::new(r),
            next: 0,
            notes: Vec::new(),
        }
    }

    async fn send(&mut self, v: Value) {
        write_frame(&mut self.w, v.to_string().as_bytes())
            .await
            .expect("write to the bridge");
    }

    async fn read_msg(&mut self) -> Message {
        let frame = tokio::time::timeout(WAIT, read_frame(&mut self.r))
            .await
            .expect("timed out waiting for the bridge")
            .expect("readable frame")
            .expect("the bridge closed its output");
        Message::parse(&frame).expect("the bridge sent a valid message")
    }

    async fn call(&mut self, method: &str, params: Value) -> RpcResult {
        self.next += 1;
        let id = self.next;
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
            .await;
        loop {
            match self.read_msg().await {
                Message::Response {
                    id: Id::Num(n),
                    result,
                } if n == id => return Ok(result),
                Message::ErrorResponse {
                    id: Id::Num(n),
                    error,
                } if n == id => return Err((error.code, error.message)),
                Message::Notification { method, params } => {
                    self.notes.push((method, params.unwrap_or(Value::Null)));
                }
                other => panic!("unexpected message: {other:?}"),
            }
        }
    }

    async fn note(&mut self, method: &str) -> Value {
        loop {
            if let Some(i) = self.notes.iter().position(|(n, _)| n == method) {
                return self.notes.remove(i).1;
            }
            match self.read_msg().await {
                Message::Notification { method, params } => {
                    self.notes.push((method, params.unwrap_or(Value::Null)));
                }
                other => panic!("unexpected message: {other:?}"),
            }
        }
    }

    /// Signs in as `fake-user` and connects the account.
    async fn sign_in(&mut self) {
        let start = self
            .call(m::LOGIN_START, json!({"flow": "user_input"}))
            .await
            .expect("login.start");
        let done = self
            .call(
                m::LOGIN_SUBMIT,
                json!({"loginId": start["loginId"], "values": {
                    "account": "fake-user", "password": {"secret": "FAKE-PASSWORD"}, "region": ""
                }}),
            )
            .await
            .expect("login.submit");
        assert_eq!(done["step"], "complete");
        let reply = self
            .call(
                m::ACCOUNT_CONNECT,
                json!({"accountId": done["accountId"], "credentials": done["credentials"]}),
            )
            .await
            .expect("account.connect");
        assert!(reply.is_null());
        assert_eq!(self.note(m::ACCOUNT_STATE).await["state"], "CONNECTING");
        assert_eq!(self.note(m::ACCOUNT_STATE).await["state"], "CONNECTED");
    }

    /// `stream.open` of `device` on a fresh pipe.
    async fn open(&mut self, device: &str, stream: &str, pipe: &Pipe) -> RpcResult {
        self.call(
            m::STREAM_OPEN,
            json!({"deviceId": device, "stream": stream, "prefer": ["rtsp", "pipe"],
                   "pipeName": pipe.name}),
        )
        .await
    }

    async fn playback(&mut self, device: &str, from: &str, to: &str, pipe: &Pipe) -> RpcResult {
        self.call(
            m::PLAYBACK_OPEN,
            json!({"deviceId": device, "source": "sd", "from": from, "to": to,
                   "prefer": ["pipe"], "pipeName": pipe.name}),
        )
        .await
    }
}

type Duplex = Client<DuplexStream, DuplexStream>;

fn fixture() -> FakeFixture {
    let dev = |serial: &str, name: &str| FakeDevice {
        serial: serial.into(),
        name: name.into(),
        model: Some("CS-H8c".into()),
        firmware: None,
        online: true,
        ptz: false,
        presets: Vec::new(),
        switches: Vec::new(),
        siren: false,
        alarm_light: false,
        image_flip: false,
        ..FakeDevice::default()
    };
    // The hall camera has a cloud plan with two recordings inside FROM..TO and one after.
    let hall = FakeDevice {
        cloud: Some(vec![
            [1_735_690_200, 1_735_690_230],
            [1_735_692_000, 1_735_692_060],
            [1_735_700_000, 1_735_700_100],
        ]),
        ..dev("FAKE0000001", "Hall")
    };
    FakeFixture {
        devices: Some(vec![
            hall,
            dev(CRASH_SERIAL, "Crash"),
            dev(OFFLINE_SERIAL, "Offline"),
        ]),
        ..FakeFixture::standard()
    }
}

fn opts_with_helper() -> ServeOpts {
    ServeOpts {
        helper: Some(HelperCmd::fake(env!("CARGO_BIN_EXE_camdeck-bridge-ezviz"))),
        ..ServeOpts::default()
    }
}

/// A signed-in bridge on in-process duplex streams.
async fn start(opts: ServeOpts) -> (Duplex, JoinHandle<()>) {
    let api: Arc<dyn CloudApi> = Arc::new(FakeApi::from_fixture(fixture()));
    let (c2s_w, s_r) = tokio::io::duplex(1 << 16);
    let (s_w, s2c_r) = tokio::io::duplex(1 << 16);
    let handle = tokio::spawn(serve(s_r, s_w, api, opts));
    let mut c = Client::new(c2s_w, s2c_r);
    c.sign_in().await;
    (c, handle)
}

// ---- the named pipe the core would create ------------------------------------------------

/// One section 7.3 record.
#[derive(Debug, Clone)]
struct Rec {
    kind: u8,
    pts_us: u64,
    payload: Vec<u8>,
}

impl Rec {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.payload).into_owned()
    }
}

enum Event {
    Rec(Rec),
    Disconnected,
}

/// A pipe server that, like the core, listens again after every client disconnect so a
/// restarted helper can reconnect.
struct Pipe {
    name: String,
    rx: mpsc::UnboundedReceiver<Event>,
    task: JoinHandle<()>,
}

impl Drop for Pipe {
    fn drop(&mut self) {
        self.task.abort();
    }
}

static PIPE_SEQ: AtomicU32 = AtomicU32::new(0);

async fn read_record(server: &mut NamedPipeServer) -> Option<Rec> {
    let mut len = [0u8; 4];
    server.read_exact(&mut len).await.ok()?;
    let len = u32::from_le_bytes(len) as usize;
    if !(9..=1 << 20).contains(&len) {
        return None;
    }
    let mut body = vec![0u8; len];
    server.read_exact(&mut body).await.ok()?;
    Some(Rec {
        kind: body[0],
        pts_us: u64::from_le_bytes(body[1..9].try_into().unwrap()),
        payload: body[9..].to_vec(),
    })
}

fn pipe_server() -> Pipe {
    let name = format!(
        r"\\.\pipe\camdeck-test-{}-{}",
        std::process::id(),
        PIPE_SEQ.fetch_add(1, Ordering::Relaxed)
    );
    let mut server = ServerOptions::new()
        .first_pipe_instance(true)
        .create(&name)
        .expect("create the pipe");
    let (tx, rx) = mpsc::unbounded_channel();
    let task = tokio::spawn(async move {
        loop {
            if server.connect().await.is_err() {
                return;
            }
            while let Some(rec) = read_record(&mut server).await {
                if tx.send(Event::Rec(rec)).is_err() {
                    return;
                }
            }
            if tx.send(Event::Disconnected).is_err() {
                return;
            }
            let _ = server.disconnect();
        }
    });
    Pipe { name, rx, task }
}

impl Pipe {
    async fn event(&mut self) -> Event {
        tokio::time::timeout(WAIT, self.rx.recv())
            .await
            .expect("timed out waiting for the pipe")
            .expect("the pipe task ended")
    }

    async fn rec(&mut self) -> Rec {
        match self.event().await {
            Event::Rec(r) => r,
            Event::Disconnected => panic!("the helper disconnected"),
        }
    }

    /// Reads until the client disconnects; the records seen on the way.
    async fn until_disconnect(&mut self) -> Vec<Rec> {
        let mut seen = Vec::new();
        loop {
            match self.event().await {
                Event::Rec(r) => seen.push(r),
                Event::Disconnected => return seen,
            }
        }
    }
}

const T_H264: u8 = 1;
const T_CONFIG: u8 = 3;
const T_END: u8 = 255;

// ---- live --------------------------------------------------------------------------------

#[tokio::test]
async fn live_main_delivers_config_then_an_idr_access_unit() {
    let (mut c, _) = start(opts_with_helper()).await;
    let mut pipe = pipe_server();
    let open = c.open(CAM, "main", &pipe).await.expect("stream.open");
    assert_eq!(open["kind"], "pipe");
    assert_eq!(open["url"], pipe.name.as_str());
    assert_eq!(open["codec"], "h264");
    assert!(open.get("expiresAt").is_none(), "no expiry on a live pipe");
    assert!(open.get("auth").is_none());
    let id = open["sessionId"].as_str().unwrap().to_string();
    assert!(id.starts_with("s-"));

    let config = pipe.rec().await;
    assert_eq!(config.kind, T_CONFIG);
    let echo = config.text();
    assert!(
        echo.contains("stream=1") && echo.contains("cmd=live"),
        "{echo}"
    );
    let idr = pipe.rec().await;
    assert_eq!(idr.kind, T_H264);
    assert!(idr.payload.windows(5).any(|w| w == [0, 0, 0, 1, 0x65]));
    let p = pipe.rec().await;
    assert_eq!(p.kind, T_H264);
    assert!(p.pts_us > idr.pts_us);

    // keepalive of a live session: no expiry, so an empty object.
    let ka = c
        .call(m::STREAM_KEEPALIVE, json!({"sessionId": id}))
        .await
        .unwrap();
    assert_eq!(ka, json!({}));

    // close: the reply comes after the helper is gone, so the pipe sees EOF; a second close
    // is not an error.
    assert!(
        c.call(m::STREAM_CLOSE, json!({"sessionId": id}))
            .await
            .unwrap()
            .is_null()
    );
    pipe.until_disconnect().await;
    assert!(
        c.call(m::STREAM_CLOSE, json!({"sessionId": id}))
            .await
            .unwrap()
            .is_null()
    );
    let gone = c
        .call(m::STREAM_KEEPALIVE, json!({"sessionId": id}))
        .await
        .unwrap_err();
    assert_eq!(gone.0, INVALID_PARAMS);
    // Closing ourselves is not an ending.
    assert!(c.notes.iter().all(|(n, _)| n != m::STREAM_ENDED));
}

#[tokio::test]
async fn live_sub_reaches_the_helper_as_stream_two() {
    let (mut c, _) = start(opts_with_helper()).await;
    let mut pipe = pipe_server();
    let open = c.open(CAM, "sub", &pipe).await.unwrap();
    let echo = pipe.rec().await.text();
    assert!(echo.contains("stream=2"), "{echo}");
    c.call(m::STREAM_CLOSE, json!({"sessionId": open["sessionId"]}))
        .await
        .unwrap();
}

#[tokio::test]
async fn keepalive_of_an_unknown_session_is_invalid_params() {
    let (mut c, _) = start(opts_with_helper()).await;
    let err = c
        .call(m::STREAM_KEEPALIVE, json!({"sessionId": "s-999"}))
        .await
        .unwrap_err();
    assert_eq!(err.0, INVALID_PARAMS);
    // An unknown id closes quietly.
    assert!(
        c.call(m::STREAM_CLOSE, json!({"sessionId": "s-999"}))
            .await
            .unwrap()
            .is_null()
    );
}

#[tokio::test]
async fn a_crashing_helper_is_restarted_then_the_session_ends_with_error() {
    let (mut c, _) = start(opts_with_helper()).await;
    let mut pipe = pipe_server();
    let open = c.open(CRASH_CAM, "main", &pipe).await.unwrap();
    let id = open["sessionId"].as_str().unwrap().to_string();

    // Config, IDR, one P frame, then the crash; the respawn writes a second Config.
    let mut configs = 0;
    let mut disconnects = 0;
    while configs < 2 {
        match pipe.event().await {
            Event::Rec(r) if r.kind == T_CONFIG => configs += 1,
            Event::Rec(_) => {}
            Event::Disconnected => disconnects += 1,
        }
    }
    assert!(
        disconnects >= 1,
        "the first helper died before the second began"
    );

    // Three restarts (0.5, 1, 2 s) and then the session gives up.
    let ended = c.note(m::STREAM_ENDED).await;
    assert_eq!(ended["sessionId"], id.as_str());
    assert_eq!(ended["reason"], "error");
    assert_eq!(ended["message"], "fake crash");
    let err = c
        .call(m::STREAM_KEEPALIVE, json!({"sessionId": id}))
        .await
        .unwrap_err();
    assert_eq!(err.0, INVALID_PARAMS);
    // Closing an ended session is quiet.
    assert!(
        c.call(m::STREAM_CLOSE, json!({"sessionId": id}))
            .await
            .unwrap()
            .is_null()
    );
}

#[tokio::test]
async fn an_offline_camera_ends_the_session_with_offline() {
    let (mut c, _) = start(opts_with_helper()).await;
    let pipe = pipe_server();
    let open = c.open(OFFLINE_CAM, "main", &pipe).await.unwrap();
    let ended = c.note(m::STREAM_ENDED).await;
    assert_eq!(ended["sessionId"], open["sessionId"]);
    assert_eq!(ended["reason"], "offline");
    assert_eq!(ended["message"], "camera offline (fake)");
}

// ---- playback ----------------------------------------------------------------------------

#[tokio::test]
async fn playback_list_clips_the_recordings_to_the_range() {
    let (mut c, _) = start(opts_with_helper()).await;
    let list = c
        .call(
            m::PLAYBACK_LIST,
            json!({"deviceId": CAM, "source": "sd", "from": FROM, "to": TO}),
        )
        .await
        .unwrap();
    // The fake helper reports one record starting before the range, one inside, one running
    // past its end and one after it.
    assert_eq!(
        list["segments"],
        json!([
            {"from": FROM, "to": "2025-01-01T00:06:00Z"},
            {"from": "2025-01-01T00:20:00Z", "to": "2025-01-01T00:30:00Z"},
            {"from": "2025-01-01T00:54:00Z", "to": TO},
        ])
    );
    // `source` defaults to the SD card.
    let again = c
        .call(
            m::PLAYBACK_LIST,
            json!({"deviceId": CAM, "from": FROM, "to": TO}),
        )
        .await
        .unwrap();
    assert_eq!(again, list);
}

#[tokio::test]
async fn playback_list_failure_is_a_vendor_error() {
    let (mut c, _) = start(opts_with_helper()).await;
    let err = c
        .call(
            m::PLAYBACK_LIST,
            json!({"deviceId": OFFLINE_CAM, "from": FROM, "to": TO}),
        )
        .await
        .unwrap_err();
    assert_eq!(err.0, camdeck_bridge::proto::codes::VENDOR);
    assert_eq!(err.1, "camera offline (fake)");
}

#[tokio::test]
async fn playback_streams_the_range_then_ends_as_expired() {
    let (mut c, _) = start(opts_with_helper()).await;
    let mut pipe = pipe_server();
    let open = c
        .playback(CAM, FROM, TO, &pipe)
        .await
        .expect("playback.open");
    assert_eq!(open["kind"], "pipe");
    assert_eq!(open["url"], pipe.name.as_str());
    assert!(open.get("expiresAt").is_none());

    let echo = pipe.rec().await.text();
    assert!(echo.contains("cmd=playback"), "{echo}");
    assert!(
        echo.contains(&format!("begin={T0} end={}", T0 + 3600)),
        "{echo}"
    );
    let recs = pipe.until_disconnect().await;
    assert_eq!(recs.last().map(|r| r.kind), Some(T_END));
    assert!(recs.iter().any(|r| r.kind == T_H264));

    let ended = c.note(m::STREAM_ENDED).await;
    assert_eq!(ended["sessionId"], open["sessionId"]);
    assert_eq!(ended["reason"], "expired");
    assert_eq!(ended["message"], "playback range finished");
}

#[tokio::test]
async fn playback_respawn_resumes_from_last_timestamp_minus_overlap() {
    let (mut c, _) = start(opts_with_helper()).await;
    let mut pipe = pipe_server();
    let open = c
        .playback(CRASH_CAM, FROM, TO, &pipe)
        .await
        .expect("playback.open");
    let id = open["sessionId"].as_str().unwrap().to_string();

    let mut configs = Vec::new();
    while configs.len() < 2 {
        match pipe.event().await {
            Event::Rec(r) if r.kind == T_CONFIG => configs.push(r.text()),
            Event::Rec(_) => {}
            Event::Disconnected => {}
        }
    }
    assert!(
        configs[0].contains(&format!("begin={T0} end={}", T0 + 3600)),
        "first config: {}",
        configs[0]
    );
    assert!(
        configs[1].contains(&format!("begin={} end={}", T0 + 3, T0 + 3600)),
        "respawned config: {}",
        configs[1]
    );

    let ended = c.note(m::STREAM_ENDED).await;
    assert_eq!(ended["sessionId"], id.as_str());
    assert_eq!(ended["reason"], "error");
    assert_eq!(ended["message"], "fake crash");
}

#[tokio::test]
async fn seek_is_a_new_playback_open_with_a_new_range() {
    let (mut c, _) = start(opts_with_helper()).await;
    let mut first = pipe_server();
    let a = c.playback(CAM, FROM, TO, &first).await.unwrap();
    first.rec().await;
    c.call(m::STREAM_CLOSE, json!({"sessionId": a["sessionId"]}))
        .await
        .unwrap();

    let mut second = pipe_server();
    let b = c
        .playback(CAM, "2025-01-01T00:30:00Z", TO, &second)
        .await
        .unwrap();
    assert_ne!(a["sessionId"], b["sessionId"]);
    let echo = second.rec().await.text();
    assert!(
        echo.contains(&format!("begin={} end={}", T0 + 1800, T0 + 3600)),
        "{echo}"
    );
}

// ---- parameter checks --------------------------------------------------------------------

#[tokio::test]
async fn stream_open_checks_its_parameters() {
    let (mut c, _) = start(opts_with_helper()).await;
    let good = r"\\.\pipe\camdeck-test-params";
    async fn open(c: &mut Duplex, good: &str, p: Value) -> i32 {
        let mut base = json!({"deviceId": CAM, "stream": "main", "prefer": ["pipe"],
                              "pipeName": good});
        for (k, v) in p.as_object().unwrap() {
            base[k] = v.clone();
        }
        c.call(m::STREAM_OPEN, base).await.unwrap_err().0
    }

    assert_eq!(
        open(&mut c, good, json!({"prefer": ["rtsp"]})).await,
        NOT_SUPPORTED
    );
    assert_eq!(
        open(&mut c, good, json!({"prefer": []})).await,
        NOT_SUPPORTED
    );
    for bad in [
        r"\\.\pipe\other-name",
        r"\\.\pipe\camdeck-",
        r"\\.\pipe\camdeck-a\b",
        r"\\.\pipe\camdeck-a\..\b",
        r"C:\temp\camdeck-x",
        "",
    ] {
        assert_eq!(
            open(&mut c, good, json!({"pipeName": bad})).await,
            INVALID_PARAMS,
            "{bad}"
        );
    }
    let long = format!(r"\\.\pipe\camdeck-{}", "a".repeat(300));
    assert_eq!(
        open(&mut c, good, json!({"pipeName": long})).await,
        INVALID_PARAMS
    );
    assert_eq!(
        open(&mut c, good, json!({"stream": "ultra"})).await,
        INVALID_PARAMS
    );
    assert_eq!(
        open(&mut c, good, json!({"deviceId": "other:xyz"})).await,
        INVALID_PARAMS
    );

    // Without a pipeName at all.
    let err = c
        .call(
            m::STREAM_OPEN,
            json!({"deviceId": CAM, "stream": "main", "prefer": ["pipe"]}),
        )
        .await
        .unwrap_err();
    assert_eq!(err.0, INVALID_PARAMS);
    assert!(c.notes.iter().all(|(n, _)| n != m::STREAM_ENDED));
}

#[tokio::test]
async fn playback_checks_its_parameters() {
    let (mut c, _) = start(opts_with_helper()).await;
    let pipe = r"\\.\pipe\camdeck-test-params";
    let list = |source: &str, from: &str, to: &str| json!({"deviceId": CAM, "source": source, "from": from, "to": to});
    let open = |source: &str, from: &str, to: &str, pipe_name: &str| {
        json!({"deviceId": CAM, "source": source, "from": from, "to": to,
               "prefer": ["pipe"], "pipeName": pipe_name})
    };

    // Cloud recordings are listed, clipped to the range, but cannot be played.
    let got = c
        .call(m::PLAYBACK_LIST, list("cloud", FROM, TO))
        .await
        .expect("cloud list");
    assert_eq!(
        got,
        json!({"segments": [
            {"from": "2025-01-01T00:10:00Z", "to": "2025-01-01T00:10:30Z"},
            {"from": "2025-01-01T00:40:00Z", "to": "2025-01-01T00:41:00Z"},
        ]})
    );
    let err = c
        .call(m::PLAYBACK_OPEN, open("cloud", FROM, TO, pipe))
        .await
        .unwrap_err();
    assert_eq!(err.0, NOT_SUPPORTED);
    // A camera without a cloud plan has nothing to list.
    let no_plan = json!({"deviceId": format!("ezviz:{CRASH_SERIAL}"), "source": "cloud",
                         "from": FROM, "to": TO});
    let err = c.call(m::PLAYBACK_LIST, no_plan).await.unwrap_err();
    assert_eq!(err.0, NOT_SUPPORTED);
    let rtsp_only = json!({"deviceId": CAM, "from": FROM, "to": TO,
                           "prefer": ["rtsp"], "pipeName": pipe});
    assert_eq!(
        c.call(m::PLAYBACK_OPEN, rtsp_only).await.unwrap_err().0,
        NOT_SUPPORTED
    );

    // Bad values.
    let week_plus = "2025-01-08T00:00:01Z";
    for params in [
        list("tape", FROM, TO),
        list("sd", "yesterday", TO),
        list("sd", TO, FROM),
        list("sd", FROM, FROM),
        list("sd", "1969-12-31T23:00:00Z", TO),
        list("sd", FROM, week_plus),
    ] {
        assert_eq!(
            c.call(m::PLAYBACK_LIST, params.clone())
                .await
                .unwrap_err()
                .0,
            INVALID_PARAMS,
            "{params}"
        );
    }
    for params in [
        open("sd", FROM, week_plus, pipe),
        open("sd", TO, FROM, pipe),
        open("sd", FROM, TO, r"\\.\pipe\not-ours"),
    ] {
        assert_eq!(
            c.call(m::PLAYBACK_OPEN, params.clone())
                .await
                .unwrap_err()
                .0,
            INVALID_PARAMS,
            "{params}"
        );
    }
    // Exactly seven days is allowed (checked as far as the range: the list answers).
    let ok = c
        .call(m::PLAYBACK_LIST, list("sd", FROM, "2025-01-08T00:00:00Z"))
        .await
        .unwrap();
    assert!(ok["segments"].is_array());
}

#[tokio::test]
async fn without_a_helper_open_is_not_supported() {
    let (mut c, _) = start(ServeOpts::default()).await;
    let pipe = pipe_server();
    let err = c.open(CAM, "main", &pipe).await.unwrap_err();
    assert_eq!(err.0, NOT_SUPPORTED);
    assert_eq!(
        err.1,
        "live video and playback are not available on this platform"
    );
}

#[tokio::test]
async fn shutdown_stops_every_helper() {
    let (mut c, handle) = start(opts_with_helper()).await;
    let mut pipe = pipe_server();
    c.open(CAM, "main", &pipe).await.unwrap();
    pipe.rec().await;
    c.call(m::SHUTDOWN, json!({})).await.unwrap();
    pipe.until_disconnect().await;
    c.send(json!({"jsonrpc": "2.0", "method": m::EXIT})).await;
    tokio::time::timeout(Duration::from_secs(5), handle)
        .await
        .expect("serve returns after exit")
        .expect("serve does not panic");
}

// ---- secrets never leave the bridge ------------------------------------------------------

/// The real bridge executable, with a session id sentinel planted in the fixture: it must not
/// reach the bridge's stderr, any error or notification, or the helper's pipe stream.
#[tokio::test]
async fn the_session_id_never_reaches_logs_errors_or_the_pipe() {
    const PREFIX: &str = "FAKE-SESSION-SECRET-";
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fixture.json");
    let mut fx = serde_json::to_value(json!({
        "accountId": "",
        "fields": {"account": "fake-user", "password": "FAKE-PASSWORD", "region": ""},
        "sessionIdPrefix": PREFIX,
        "devices": [
            {"serial": "FAKE0000001", "name": "Hall"},
            {"serial": CRASH_SERIAL, "name": "Crash"}
        ]
    }))
    .unwrap();
    fx["mfa"] = json!(false);
    std::fs::write(&path, fx.to_string()).unwrap();

    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_camdeck-bridge-ezviz"))
        .args(["--stdio", "--fake", "--fixture"])
        .arg(&path)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .expect("start the bridge");
    let mut stderr = child.stderr.take().unwrap();
    let err_task = tokio::spawn(async move {
        let mut text = Vec::new();
        let _ = stderr.read_to_end(&mut text).await;
        text
    });
    let mut c = Client::new(child.stdin.take().unwrap(), child.stdout.take().unwrap());
    c.sign_in().await;

    let mut leaked = Vec::new();
    let mut check = |what: &str, text: String| {
        if text.contains(PREFIX) {
            leaked.push(what.to_string());
        }
    };

    // A good stream: nothing from the helper carries the session id.
    let mut pipe = pipe_server();
    let open = c.open(CAM, "main", &pipe).await.unwrap();
    check("open reply", open.to_string());
    let config = pipe.rec().await;
    check("config record", config.text());
    assert!(config.text().contains("sid="), "the echo shows only a tail");
    let idr = pipe.rec().await;
    check("idr record", idr.text());
    c.call(m::STREAM_CLOSE, json!({"sessionId": open["sessionId"]}))
        .await
        .unwrap();

    // A failing one, through the supervisor, and its ending.
    let crash_pipe = pipe_server();
    let open = c.open(CRASH_CAM, "main", &crash_pipe).await.unwrap();
    let ended = c.note(m::STREAM_ENDED).await;
    check("stream.ended", ended.to_string());
    assert_eq!(ended["sessionId"], open["sessionId"]);
    let err = c
        .call(m::STREAM_KEEPALIVE, json!({"sessionId": "s-0"}))
        .await
        .unwrap_err();
    check("error reply", err.1);

    c.call(m::SHUTDOWN, json!({})).await.unwrap();
    c.send(json!({"jsonrpc": "2.0", "method": m::EXIT})).await;
    let _ = tokio::time::timeout(Duration::from_secs(5), child.wait()).await;
    let stderr = String::from_utf8_lossy(&err_task.await.unwrap()).into_owned();
    check("bridge stderr", stderr);
    assert!(leaked.is_empty(), "the session id leaked into: {leaked:?}");
}
