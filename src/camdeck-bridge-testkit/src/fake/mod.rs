//! Fake bridge behaviour used by camdeck-bridge-fake.
//!
//! [`serve`] speaks camdeck-bridge/1 over any async reader/writer pair, so tests drive it
//! in-process over `tokio::io::duplex` and the bin wires it to stdin/stdout.

pub mod faults;
pub mod state;

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use camdeck_bridge::proto::codes::{
    AUTH, INCOMPATIBLE, INVALID_PARAMS, METHOD_NOT_FOUND, NOT_SUPPORTED,
};
use camdeck_bridge::proto::framing::{read_frame, write_frame};
use camdeck_bridge::proto::message::{Id, Message, RpcError};
use camdeck_bridge::proto::methods as m;
use serde_json::{Value, json};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};

pub use faults::Faults;
pub use state::Fixture;
use state::{DEVICES, FakeDevice, REFRESHED_TOKEN, State};

/// Test-only inbound notification: end a stream session (`{sessionId}`).
pub const FAKE_END_STREAM: &str = "$/fake.endStream";
/// Test-only inbound notification: rotate credentials (`{accountId}`).
pub const FAKE_REFRESH_CREDENTIALS: &str = "$/fake.refreshCredentials";

/// The only protocol version the fake speaks.
pub const PROTOCOL_VERSION: &str = "1.0";

/// How [`serve`] ended. The bin turns it into the process exit code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServeExit {
    /// `exit` notification received.
    Exit,
    /// stdin closed.
    Eof,
    /// stdin closed under `--crash-on-eof`.
    EofCrash,
    /// `--crash-after N` triggered.
    Crash,
    /// A frame could not be read.
    FrameError,
}

impl ServeExit {
    /// Process exit code.
    pub fn code(self) -> i32 {
        match self {
            ServeExit::Exit | ServeExit::Eof => 0,
            ServeExit::FrameError => 1,
            ServeExit::Crash => 3,
            ServeExit::EofCrash => faults::CRASH_ON_EOF_EXIT_CODE,
        }
    }
}

/// Writes one JSON log line to stderr (bp §11). Never pass secrets in `fields`.
pub fn log(level: &str, msg: &str, fields: Value) {
    eprintln!(
        "{}",
        json!({"ts": now_rfc3339(), "level": level, "msg": msg, "fields": fields})
    );
}

fn now_rfc3339() -> String {
    rfc3339(OffsetDateTime::now_utc())
}

#[allow(
    clippy::expect_used,
    reason = "RFC 3339 formats every UTC time in range"
)]
fn rfc3339(t: OffsetDateTime) -> String {
    t.format(&Rfc3339).expect("UTC timestamps always format")
}

struct Out {
    w: Pin<Box<dyn AsyncWrite + Send>>,
    garbage_pending: bool,
}

struct Shared {
    out: tokio::sync::Mutex<Out>,
    state: Mutex<State>,
    faults: Faults,
}

impl Shared {
    /// Writes `msgs` in order under one lock, so a reply and its follow-ups stay together.
    async fn send(&self, msgs: &[Message]) {
        let mut out = self.out.lock().await;
        if out.garbage_pending {
            out.garbage_pending = false;
            if let Err(e) = out.w.write_all(faults::STDOUT_GARBAGE).await {
                log(
                    "error",
                    "stdout write failed",
                    json!({"error": e.to_string()}),
                );
            }
        }
        for msg in msgs {
            if let Err(e) = write_frame(&mut out.w, &msg.to_vec()).await {
                log(
                    "error",
                    "stdout write failed",
                    json!({"error": e.to_string()}),
                );
                return;
            }
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }
}

fn note(method: &str, params: Value) -> Message {
    Message::Notification {
        method: method.to_owned(),
        params: Some(params),
    }
}

fn reply(id: Id, result: Result<Value, RpcError>) -> Message {
    match result {
        Ok(result) => Message::Response { id, result },
        Err(error) => Message::ErrorResponse { id, error },
    }
}

/// A handler's outcome: the reply, then notifications to send right after it.
type Handled = (Result<Value, RpcError>, Vec<Message>);

fn only(result: Result<Value, RpcError>) -> Handled {
    (result, Vec::new())
}

/// Runs the fake bridge over `reader`/`writer` until exit, EOF, a crash fault or a frame
/// error, and says which.
///
/// Requests are answered on their own tokio task, so `$/ping` is answered concurrently.
/// `initialize`, and every request under `--crash-after`, is handled inline so the hang and
/// crash points are deterministic.
pub async fn serve<R, W>(reader: R, writer: W, faults: Faults, fixture: Fixture) -> ServeExit
where
    R: AsyncRead + Unpin + Send,
    W: AsyncWrite + Unpin + Send + 'static,
{
    let mut reader = BufReader::new(reader);
    let shared = Arc::new(Shared {
        out: tokio::sync::Mutex::new(Out {
            w: Box::pin(writer),
            garbage_pending: faults.stdout_garbage,
        }),
        state: Mutex::new(State::new(fixture)),
        faults,
    });
    let crash_after = shared.faults.crash_after;
    if crash_after == Some(0) {
        log("warn", "crash fault", json!({"after": 0}));
        return ServeExit::Crash;
    }
    let mut count: u64 = 0;
    loop {
        let frame = match read_frame(&mut reader).await {
            Ok(Some(frame)) => frame,
            Ok(None) => {
                log("info", "stdin closed", json!({}));
                if shared.faults.crash_on_eof {
                    log("warn", "crash fault", json!({"on": "eof"}));
                    return ServeExit::EofCrash;
                }
                return ServeExit::Eof;
            }
            Err(e) => {
                log("error", "bad frame", json!({"error": e.to_string()}));
                return ServeExit::FrameError;
            }
        };
        count += 1;
        match Message::parse(&frame) {
            Err(error) => {
                log("warn", "unparsable message", json!({"code": error.code}));
                shared
                    .send(&[Message::ErrorResponse {
                        id: Id::Null,
                        error,
                    }])
                    .await;
            }
            Ok(Message::Request { id, method, params }) => {
                log("debug", "request", json!({"method": method}));
                let params = params.unwrap_or(Value::Null);
                if method == m::INITIALIZE || crash_after.is_some() {
                    let is_init = method == m::INITIALIZE;
                    handle_request(shared.clone(), id, method, params).await;
                    if is_init && shared.faults.hang {
                        log("warn", "hang fault", json!({}));
                        std::future::pending::<()>().await;
                    }
                } else {
                    tokio::spawn(handle_request(shared.clone(), id, method, params));
                }
            }
            Ok(Message::Notification { method, params }) => {
                log("debug", "notification", json!({"method": method}));
                if method == m::EXIT {
                    return ServeExit::Exit;
                }
                handle_notification(&shared, &method, params.unwrap_or(Value::Null)).await;
            }
            Ok(Message::Response { .. } | Message::ErrorResponse { .. }) => {}
        }
        if crash_after == Some(count) {
            log("warn", "crash fault", json!({"after": count}));
            return ServeExit::Crash;
        }
    }
}

fn handle_request(
    shared: Arc<Shared>,
    id: Id,
    method: String,
    params: Value,
) -> Pin<Box<dyn Future<Output = ()> + Send>> {
    Box::pin(async move {
        if method == m::PING && shared.faults.slow_ping {
            tokio::time::sleep(faults::SLOW_PING_DELAY).await;
        }
        let (result, follow) = dispatch(&shared, &method, &params);
        let mut msgs = Vec::with_capacity(1 + follow.len());
        msgs.push(reply(id, result));
        msgs.extend(follow);
        shared.send(&msgs).await;
    })
}

fn dispatch(shared: &Arc<Shared>, method: &str, p: &Value) -> Handled {
    match method {
        m::INITIALIZE => only(initialize(p)),
        m::SHUTDOWN | m::LOGIN_CANCEL | m::ACCOUNT_DISCONNECT | m::ACCOUNT_LOGOUT => {
            only(Ok(Value::Null))
        }
        m::PING => only(Ok(json!({}))),
        m::LOGIN_START => only(login_start(shared, p)),
        m::LOGIN_SUBMIT => only(login_submit(shared, p)),
        m::ACCOUNT_CONNECT => account_connect(shared, p),
        m::DEVICES_LIST => only(devices_list(shared, p)),
        m::STREAM_OPEN => only(stream_open(shared, p)),
        m::STREAM_CLOSE => only(str_param(p, "sessionId").map(|s| {
            shared.state().sessions.remove(&s);
            Value::Null
        })),
        m::STREAM_KEEPALIVE => only(str_param(p, "sessionId").map(|_| Value::Null)),
        m::PTZ_MOVE => ptz_move(shared, p),
        m::PTZ_STOP => ptz_stop(shared, p),
        m::PTZ_POINT
        | m::PTZ_PRESETS_LIST
        | m::PTZ_PRESETS_GOTO
        | m::PTZ_PRESETS_SET
        | m::PTZ_PRESETS_REMOVE
        | m::PTZ_PRESETS_RENAME
        | m::SNAPSHOT_GET
        | m::EVENTS_SUBSCRIBE
        | m::EVENTS_UNSUBSCRIBE
        | m::EVENTS_LIST
        | m::EVENTS_PICTURE
        | m::AUDIO_TALK_OPEN
        | m::PLAYBACK_LIST
        | m::PLAYBACK_OPEN => only(Err(not_supported(method))),
        _ => only(Err(RpcError::new(
            METHOD_NOT_FOUND,
            format!("method not found: {method}"),
        ))),
    }
}

/// Handles the test-only `$/fake.*` notifications. Every other notification is ignored,
/// unless `--reply-to-notifications` is set, which answers unknown ones with a -32601
/// error carrying `id: null` (violates bp §3).
async fn handle_notification(shared: &Shared, method: &str, p: Value) {
    if shared.faults.fake {
        let msg = match method {
            FAKE_END_STREAM => {
                let Ok(session_id) = str_param(&p, "sessionId") else {
                    return;
                };
                shared.state().sessions.remove(&session_id);
                let reason = str_param(&p, "reason").unwrap_or_else(|_| "test".into());
                Some(note(
                    m::STREAM_ENDED,
                    json!({"sessionId": session_id, "reason": reason}),
                ))
            }
            FAKE_REFRESH_CREDENTIALS => {
                let Ok(account_id) = str_param(&p, "accountId") else {
                    return;
                };
                shared
                    .state()
                    .valid_tokens
                    .insert(REFRESHED_TOKEN.to_owned());
                Some(note(
                    m::ACCOUNT_CREDENTIALS_UPDATED,
                    json!({"accountId": account_id, "credentials": {"token": {"secret": REFRESHED_TOKEN}}}),
                ))
            }
            _ => None,
        };
        if let Some(msg) = msg {
            shared.send(&[msg]).await;
            return;
        }
    }
    if shared.faults.reply_to_notifications && method != m::INITIALIZED {
        log(
            "warn",
            "reply-to-notification fault",
            json!({"method": method}),
        );
        shared
            .send(&[Message::ErrorResponse {
                id: Id::Null,
                error: RpcError::new(METHOD_NOT_FOUND, format!("method not found: {method}")),
            }])
            .await;
    }
}

fn invalid_params(msg: impl Into<String>) -> RpcError {
    RpcError::new(INVALID_PARAMS, msg)
}

fn not_supported(what: &str) -> RpcError {
    RpcError::new(NOT_SUPPORTED, format!("not supported: {what}"))
}

fn str_param(p: &Value, key: &str) -> Result<String, RpcError> {
    p.get(key)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| invalid_params(format!("missing string param {key}")))
}

/// A login value as a string: plain text or `{"secret": ...}`.
fn login_value(v: &Value) -> Option<&str> {
    v.as_str()
        .or_else(|| v.get("secret").and_then(Value::as_str))
}

/// `MAJOR.MINOR` as numbers; a part that is not a number counts as 0.
fn version_key(v: &str) -> (u64, u64) {
    let mut parts = v.split('.').map(|p| p.parse().unwrap_or(0));
    (parts.next().unwrap_or(0), parts.next().unwrap_or(0))
}

fn initialize(p: &Value) -> Result<Value, RpcError> {
    let offered = p
        .get("protocolVersions")
        .and_then(Value::as_array)
        .ok_or_else(|| invalid_params("missing protocolVersions"))?;
    // bp §4.1: pick the highest offered version with the same MAJOR, then reply with the
    // lower of that and the version we speak.
    let ours = version_key(PROTOCOL_VERSION);
    let mut best: Option<(u64, u64)> = None;
    for v in offered {
        let Some(s) = v.as_str() else { continue };
        let key = version_key(s);
        if key.0 == ours.0 && best.is_none_or(|b| key > b) {
            best = Some(key);
        }
    }
    let Some(best) = best else {
        let mut e = RpcError::new(INCOMPATIBLE, "no common protocol version");
        e.data = Some(json!({"supported": [PROTOCOL_VERSION]}));
        return Err(e);
    };
    let chosen = if best <= ours { best } else { ours };
    Ok(json!({
        "protocolVersion": format!("{}.{}", chosen.0, chosen.1),
        "bridge": {"id": "fake", "name": "CamDeck fake bridge", "version": "1.0.0"},
        "capabilities": {
            "account": {"loginFlows": ["user_input"]},
            "devices": {"list": true, "changeNotifications": true},
            "live": {"kinds": ["rtsp"]},
            "ptz": {"continuous": true, "presets": true},
            "snapshot": true
        }
    }))
}

fn user_input(login_id: &str, error: Option<&str>) -> Value {
    let mut step = json!({
        "step": "user_input",
        "loginId": login_id,
        "fields": [
            {"name": "username", "label": "Username", "kind": "text"},
            {"name": "password", "label": "Password", "kind": "secret"}
        ]
    });
    if let Some(error) = error {
        step["error"] = json!(error);
    }
    step
}

/// `login.start`. `params.method == "qr"` (plan) or `params.flow` of `qr` /
/// `display_and_wait` (proto field name) selects the display-and-wait flow.
fn login_start(shared: &Shared, p: &Value) -> Result<Value, RpcError> {
    let is = |key: &str, values: &[&str]| {
        p.get(key)
            .and_then(Value::as_str)
            .is_some_and(|v| values.contains(&v))
    };
    let qr = is("method", &["qr"]) || is("flow", &["qr", "display_and_wait"]);
    let login_id = shared.state().new_login();
    if qr {
        return Ok(json!({
            "step": "display_and_wait",
            "loginId": login_id,
            "display": {"kind": "qr", "value": "FAKE-QR"}
        }));
    }
    Ok(user_input(&login_id, None))
}

fn login_submit(shared: &Shared, p: &Value) -> Result<Value, RpcError> {
    let login_id = str_param(p, "loginId")?;
    let mut st = shared.state();
    if !st.logins.contains(&login_id) {
        return Err(invalid_params("unknown loginId"));
    }
    let values = p.get("values").cloned().unwrap_or(Value::Null);
    let matches = st
        .fixture
        .fields
        .iter()
        .all(|(k, want)| values.get(k).and_then(login_value) == Some(want.as_str()));
    if !matches {
        return Ok(user_input(&login_id, Some("Wrong username or password")));
    }
    st.logins.remove(&login_id);
    let f = &st.fixture;
    let display_name = f.fields.get("username").unwrap_or(&f.account_id);
    Ok(json!({
        "step": "complete",
        "loginId": login_id,
        "accountId": f.account_id,
        "displayName": display_name,
        "credentials": {"token": {"secret": f.token}}
    }))
}

fn account_connect(shared: &Arc<Shared>, p: &Value) -> Handled {
    let account_id = match str_param(p, "accountId") {
        Ok(a) => a,
        Err(e) => return only(Err(e)),
    };
    let token = p
        .pointer("/credentials/token/secret")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if shared.faults.leak_secret {
        // The `--leak-secret` fault: a deliberate leak for the redaction tests.
        eprintln!("LEAK token={token}");
    }
    if !shared.state().valid_tokens.contains(token) {
        return only(Err(RpcError::new(AUTH, "bad credentials")));
    }
    if let Some(delay) = shared.faults.connect_delay {
        // Like the real cloud bridges: reply now, fetch devices in the background.
        let later = Arc::clone(shared);
        let id = account_id.clone();
        tokio::spawn(async move {
            tokio::time::sleep(delay).await;
            later.state().connected.insert(id.clone());
            later
                .send(&[note(
                    m::ACCOUNT_STATE,
                    json!({"accountId": id, "state": "CONNECTED"}),
                )])
                .await;
        });
        return (
            Ok(Value::Null),
            vec![note(
                m::ACCOUNT_STATE,
                json!({"accountId": account_id, "state": "CONNECTING"}),
            )],
        );
    }
    (
        Ok(Value::Null),
        vec![note(
            m::ACCOUNT_STATE,
            json!({"accountId": account_id, "state": "CONNECTED"}),
        )],
    )
}

fn wire_device(account_id: &str, d: &FakeDevice) -> Value {
    let streams: Vec<Value> = d
        .streams
        .iter()
        .map(|s| json!({"name": s, "codec": "h264"}))
        .collect();
    let mut caps = json!({"live": {"streams": streams}});
    if d.ptz {
        caps["ptz"] = json!({"continuous": true});
    }
    json!({
        "id": format!("fake:{}", d.vendor_id),
        "accountId": account_id,
        "name": d.name,
        "manufacturer": "CamDeck",
        "model": "Fake",
        "online": true,
        "capabilities": caps
    })
}

fn devices_list(shared: &Shared, p: &Value) -> Result<Value, RpcError> {
    let (account_id, pending) = {
        let st = shared.state();
        let id = st.fixture.account_id.clone();
        let pending = shared.faults.connect_delay.is_some() && !st.connected.contains(&id);
        (id, pending)
    };
    let wanted = p.get("accountId").and_then(Value::as_str);
    let devices: Vec<Value> = if !pending && wanted.is_none_or(|a| a == account_id) {
        DEVICES
            .iter()
            .map(|d| wire_device(&account_id, d))
            .collect()
    } else {
        Vec::new()
    };
    Ok(json!({"devices": devices}))
}

fn find_device(p: &Value) -> Result<(String, &'static FakeDevice), RpcError> {
    let id = str_param(p, "deviceId")?;
    let d = state::device(&id).ok_or_else(|| invalid_params(format!("unknown device {id}")))?;
    Ok((id, d))
}

fn stream_open(shared: &Shared, p: &Value) -> Result<Value, RpcError> {
    let (_, d) = find_device(p)?;
    let stream = str_param(p, "stream")?;
    if !d.streams.contains(&stream.as_str()) {
        return Err(invalid_params(format!("unknown stream {stream}")));
    }
    if let Some(prefer) = p.get("prefer").and_then(Value::as_array)
        && !prefer.iter().any(|k| k.as_str() == Some("rtsp"))
    {
        return Err(not_supported("only rtsp streams"));
    }
    let wants_pipe = p.get("pipeName").is_some_and(Value::is_string)
        && p.get("prefer")
            .and_then(Value::as_array)
            .is_some_and(|k| k.iter().any(|k| k.as_str() == Some("pipe")));
    let mut st = shared.state();
    let url = st.fixture.stream_url(d.vendor_id, &stream);
    let session_id = st.new_session();
    if shared.faults.stream_pipe && wants_pipe {
        // The url is a decoy: the core must connect to its own `pipeName`.
        return Ok(json!({
            "sessionId": session_id,
            "kind": "pipe",
            "url": r"\\.\pipe\camdeck-decoy",
            "codec": "h264"
        }));
    }
    Ok(json!({
        "sessionId": session_id,
        "kind": "rtsp",
        "url": url,
        "codec": "h264",
        "expiresAt": rfc3339(OffsetDateTime::now_utc() + time::Duration::minutes(10))
    }))
}

fn ptz_device(p: &Value) -> Result<String, RpcError> {
    let (id, d) = find_device(p)?;
    if d.ptz {
        Ok(id)
    } else {
        Err(not_supported("ptz"))
    }
}

/// `$/fake.ptzState`, only in `--fake` mode (bp §13 Check 9).
fn ptz_state(shared: &Shared, device_id: &str, moving: bool) -> Option<Message> {
    shared.faults.fake.then(|| {
        note(
            m::FAKE_PTZ_STATE,
            json!({"deviceId": device_id, "moving": moving, "at": now_rfc3339()}),
        )
    })
}

fn ptz_move(shared: &Arc<Shared>, p: &Value) -> Handled {
    let device_id = match ptz_device(p) {
        Ok(id) => id,
        Err(e) => return only(Err(e)),
    };
    let timeout_ms = p.get("timeoutMs").and_then(Value::as_u64).unwrap_or(1000);
    let (was_moving, generation) = {
        let mut st = shared.state();
        let motion = st.ptz.entry(device_id.clone()).or_default();
        let was = motion.moving;
        motion.moving = true;
        motion.generation += 1;
        (was, motion.generation)
    };
    let timer = shared.clone();
    let timer_device = device_id.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(timeout_ms)).await;
        let stopped = {
            let mut st = timer.state();
            match st.ptz.get_mut(&timer_device) {
                Some(motion) if motion.generation == generation && motion.moving => {
                    motion.moving = false;
                    true
                }
                _ => false,
            }
        };
        if stopped && let Some(msg) = ptz_state(&timer, &timer_device, false) {
            timer.send(&[msg]).await;
        }
    });
    let follow = if was_moving {
        Vec::new()
    } else {
        ptz_state(shared, &device_id, true).into_iter().collect()
    };
    (Ok(Value::Null), follow)
}

fn ptz_stop(shared: &Shared, p: &Value) -> Handled {
    let device_id = match ptz_device(p) {
        Ok(id) => id,
        Err(e) => return only(Err(e)),
    };
    {
        let mut st = shared.state();
        let motion = st.ptz.entry(device_id.clone()).or_default();
        motion.moving = false;
        motion.generation += 1;
    }
    (
        Ok(Value::Null),
        ptz_state(shared, &device_id, false).into_iter().collect(),
    )
}

#[cfg(test)]
mod tests {

    use std::collections::VecDeque;
    use std::time::Duration;

    use camdeck_bridge::proto::framing::{read_frame, write_frame};
    use camdeck_bridge::proto::message::{Id, Message, RpcError};
    use serde_json::{Value, json};
    use tokio::io::{AsyncReadExt, BufReader, DuplexStream, ReadHalf, WriteHalf};
    use tokio::task::JoinHandle;
    use tokio::time::timeout;

    use super::*;

    struct DuplexClient {
        w: WriteHalf<DuplexStream>,
        r: BufReader<ReadHalf<DuplexStream>>,
        next_id: i64,
        notes: VecDeque<(String, Value)>,
        task: JoinHandle<ServeExit>,
    }

    impl DuplexClient {
        async fn start(faults: Faults) -> Self {
            let (client, server) = tokio::io::duplex(1 << 20);
            let (sr, sw) = tokio::io::split(server);
            let (cr, cw) = tokio::io::split(client);
            let task = tokio::spawn(serve(sr, sw, faults, Fixture::default()));
            Self {
                w: cw,
                r: BufReader::new(cr),
                next_id: 0,
                notes: VecDeque::new(),
                task,
            }
        }

        async fn send(&mut self, msg: &Message) {
            write_frame(&mut self.w, &msg.to_vec()).await.unwrap();
        }

        async fn notify(&mut self, method: &str, params: Value) {
            let msg = Message::Notification {
                method: method.into(),
                params: Some(params),
            };
            self.send(&msg).await;
        }

        async fn next_message(&mut self) -> Message {
            let frame = timeout(Duration::from_secs(5), read_frame(&mut self.r))
                .await
                .expect("bridge answered in time")
                .unwrap()
                .expect("bridge did not close stdout");
            Message::parse(&frame).unwrap()
        }

        async fn request(&mut self, method: &str, params: Value) -> Result<Value, RpcError> {
            self.next_id += 1;
            let id = Id::Num(self.next_id);
            let msg = Message::Request {
                id: id.clone(),
                method: method.into(),
                params: Some(params),
            };
            self.send(&msg).await;
            self.wait_reply(id).await
        }

        async fn wait_reply(&mut self, want: Id) -> Result<Value, RpcError> {
            loop {
                match self.next_message().await {
                    Message::Response { id, result } if id == want => return Ok(result),
                    Message::ErrorResponse { id, error } if id == want => return Err(error),
                    Message::Notification { method, params } => {
                        self.notes
                            .push_back((method, params.unwrap_or(Value::Null)));
                    }
                    other => panic!("unexpected message {other:?}"),
                }
            }
        }

        async fn call(&mut self, method: &str, params: Value) -> Value {
            self.request(method, params).await.expect("call succeeds")
        }

        async fn call_err(&mut self, method: &str, params: Value) -> RpcError {
            self.request(method, params).await.expect_err("call fails")
        }

        /// The next notification, from the stash or the wire, within `within`.
        async fn notification(&mut self, within: Duration) -> Option<(String, Value)> {
            if let Some(n) = self.notes.pop_front() {
                return Some(n);
            }
            match timeout(within, self.next_message()).await {
                Ok(Message::Notification { method, params }) => {
                    Some((method, params.unwrap_or(Value::Null)))
                }
                Ok(other) => panic!("unexpected message {other:?}"),
                Err(_) => None,
            }
        }

        async fn init(&mut self) {
            let r = self
                .call("initialize", json!({"protocolVersions":["1.0"]}))
                .await;
            assert_eq!(r["protocolVersion"], "1.0");
        }

        async fn finish(self) -> ServeExit {
            timeout(Duration::from_secs(5), self.task)
                .await
                .expect("serve ended in time")
                .unwrap()
        }
    }

    fn fake_mode() -> Faults {
        Faults {
            fake: true,
            ..Faults::default()
        }
    }

    /// BR-09: version negotiation picks the highest common version with the same MAJOR.
    /// - offer ["1.1"] → accept and reply "1.0"
    /// - offer ["2.0"] → reject with -32001
    /// - offer ["99.0"] → reject with -32001
    /// - mixed offer ["1.1", "1.0"] → accept and reply "1.0"
    #[tokio::test]
    async fn version_negotiation_same_major_accepts_higher_minor() {
        let mut c = DuplexClient::start(Faults::default()).await;

        // Offer 1.1 (same major, higher minor) → should accept with 1.0
        let r = c
            .call("initialize", json!({"protocolVersions": ["1.1"]}))
            .await;
        assert_eq!(r["protocolVersion"], "1.0");

        // Offer 2.0 (different major) → reject
        let err = c
            .call_err("initialize", json!({"protocolVersions": ["2.0"]}))
            .await;
        assert_eq!(err.code, -32001);
        assert_eq!(err.data.unwrap()["supported"], json!(["1.0"]));

        // Offer 99.0 (different major) → reject
        let err = c
            .call_err("initialize", json!({"protocolVersions": ["99.0"]}))
            .await;
        assert_eq!(err.code, -32001);
        assert_eq!(err.data.unwrap()["supported"], json!(["1.0"]));

        // Mixed offer: ["1.1", "1.0"] → pick 1.0 (highest common)
        let r = c
            .call("initialize", json!({"protocolVersions": ["1.1", "1.0"]}))
            .await;
        assert_eq!(r["protocolVersion"], "1.0");
    }

    #[tokio::test]
    async fn transcript_section_14() {
        let mut c = DuplexClient::start(Faults::default()).await;
        let init = c
        .call(
            "initialize",
            json!({"protocolVersions":["1.0"],"core":{"name":"t","version":"0"},"locale":"vi-VN","dataDir":"E:\\x","logLevel":"info"}),
        )
        .await;
        assert_eq!(init["protocolVersion"], "1.0");
        assert_eq!(init["bridge"]["id"], "fake");
        assert_eq!(
            init["capabilities"],
            json!({"account":{"loginFlows":["user_input"]},"devices":{"list":true,"changeNotifications":true},"live":{"kinds":["rtsp"]},"ptz":{"continuous":true,"presets":true},"snapshot":true})
        );
        let err = c
            .call_err("initialize", json!({"protocolVersions":["99.0"]}))
            .await;
        assert_eq!(err.code, -32001);
        assert_eq!(err.data.unwrap()["supported"], json!(["1.0"]));
        let devs = c.call("devices.list", json!({})).await;
        assert_eq!(devs["devices"][0]["id"], "fake:CAM-0001");
        assert_eq!(devs["devices"][0]["accountId"], "acc-1");
        assert_eq!(
            devs["devices"][0]["capabilities"]["ptz"]["continuous"],
            true
        );
        assert_eq!(devs["devices"][1]["id"], "fake:CAM-0002");
        assert!(devs["devices"][1]["capabilities"].get("ptz").is_none());
        assert_eq!(
            c.call_err(
                "ptz.move",
                json!({"deviceId":"fake:CAM-0002","pan":0.1,"tilt":0,"zoom":0,"timeoutMs":500})
            )
            .await
            .code,
            -32010
        );
        assert_eq!(c.call_err("nope", json!({})).await.code, -32601);
    }

    #[tokio::test]
    async fn ptz_times_out_into_ptz_state_false() {
        let mut c = DuplexClient::start(fake_mode()).await;
        c.init().await;
        let r = c
            .call(
                "ptz.move",
                json!({"deviceId":"fake:CAM-0001","pan":0.5,"tilt":0,"zoom":0,"timeoutMs":300}),
            )
            .await;
        assert_eq!(r, Value::Null);
        let (m, p) = c.notification(Duration::from_millis(500)).await.unwrap();
        assert_eq!(m, "$/fake.ptzState");
        assert_eq!(p["deviceId"], "fake:CAM-0001");
        assert_eq!(p["moving"], true);
        assert!(p["at"].as_str().unwrap().ends_with('Z'));
        let (m, p) = c.notification(Duration::from_millis(1500)).await.unwrap();
        assert_eq!(m, "$/fake.ptzState");
        assert_eq!(p["moving"], false);
    }

    #[tokio::test]
    async fn ptz_stop_reports_stopped_at_once() {
        let mut c = DuplexClient::start(fake_mode()).await;
        c.init().await;
        c.call(
            "ptz.move",
            json!({"deviceId":"fake:CAM-0001","pan":0.5,"timeoutMs":10000}),
        )
        .await;
        c.call("ptz.stop", json!({"deviceId":"fake:CAM-0001"}))
            .await;
        let (_, p) = c.notification(Duration::from_millis(500)).await.unwrap();
        assert_eq!(p["moving"], true);
        let (_, p) = c.notification(Duration::from_millis(500)).await.unwrap();
        assert_eq!(p["moving"], false);
    }

    #[tokio::test]
    async fn no_fake_notifications_outside_fake_mode() {
        let mut c = DuplexClient::start(Faults::default()).await;
        c.init().await;
        c.call(
            "ptz.move",
            json!({"deviceId":"fake:CAM-0001","pan":0.5,"timeoutMs":50}),
        )
        .await;
        assert!(c.notification(Duration::from_millis(300)).await.is_none());
    }

    #[tokio::test]
    async fn login_then_connect_notifies_connected() {
        let mut c = DuplexClient::start(Faults::default()).await;
        c.init().await;
        let step = c.call("login.start", json!({"flow":"user_input"})).await;
        assert_eq!(step["step"], "user_input");
        assert_eq!(step["fields"][0]["name"], "username");
        assert_eq!(step["fields"][1]["kind"], "secret");
        let login_id = step["loginId"].clone();

        let wrong = c
        .call(
            "login.submit",
            json!({"loginId":login_id,"values":{"username":"fake-user","password":{"secret":"nope"}}}),
        )
        .await;
        assert_eq!(wrong["step"], "user_input");
        assert!(wrong["error"].is_string());

        let done = c
        .call(
            "login.submit",
            json!({"loginId":login_id,"values":{"username":"fake-user","password":{"secret":"FAKE-PASSWORD"}}}),
        )
        .await;
        assert_eq!(done["step"], "complete");
        assert_eq!(done["accountId"], "acc-1");
        assert_eq!(done["credentials"]["token"]["secret"], "FAKE-TOKEN");

        let bad = c
            .call_err(
                "account.connect",
                json!({"accountId":"acc-1","credentials":{"token":{"secret":"WRONG"}}}),
            )
            .await;
        assert_eq!(bad.code, -32020);
        let ok = c
            .call(
                "account.connect",
                json!({"accountId":"acc-1","credentials":{"token":{"secret":"FAKE-TOKEN"}}}),
            )
            .await;
        assert_eq!(ok, Value::Null);
        let (m, p) = c.notification(Duration::from_secs(1)).await.unwrap();
        assert_eq!(m, "account.state");
        assert_eq!(p, json!({"accountId":"acc-1","state":"CONNECTED"}));
    }

    /// `--connect-delay-ms`: connect replies at once with CONNECTING, devices appear and
    /// CONNECTED is sent only after the delay, like the real cloud bridges.
    #[tokio::test]
    async fn connect_delay_lists_devices_only_after_connected() {
        let mut c = DuplexClient::start(Faults {
            connect_delay: Some(Duration::from_millis(300)),
            ..Faults::default()
        })
        .await;
        c.init().await;
        let ok = c
            .call(
                "account.connect",
                json!({"accountId":"acc-1","credentials":{"token":{"secret":"FAKE-TOKEN"}}}),
            )
            .await;
        assert_eq!(ok, Value::Null);
        let (m, p) = c.notification(Duration::from_secs(1)).await.unwrap();
        assert_eq!(m, "account.state");
        assert_eq!(p, json!({"accountId":"acc-1","state":"CONNECTING"}));
        let early = c.call("devices.list", json!({})).await;
        assert_eq!(early["devices"], json!([]));

        let (m, p) = c.notification(Duration::from_secs(2)).await.unwrap();
        assert_eq!(m, "account.state");
        assert_eq!(p, json!({"accountId":"acc-1","state":"CONNECTED"}));
        let late = c.call("devices.list", json!({})).await;
        assert!(!late["devices"].as_array().unwrap().is_empty());
    }

    #[tokio::test]
    async fn qr_login_waits_and_can_be_cancelled() {
        let mut c = DuplexClient::start(Faults::default()).await;
        c.init().await;
        let step = c
            .call("login.start", json!({"flow":"qr","method":"qr"}))
            .await;
        assert_eq!(step["step"], "display_and_wait");
        assert_eq!(step["display"]["kind"], "qr");
        let r = c
            .call("login.cancel", json!({"loginId":step["loginId"]}))
            .await;
        assert_eq!(r, Value::Null);
        let err = c
            .call_err("login.submit", json!({"loginId":"l99","values":{}}))
            .await;
        assert_eq!(err.code, -32602);
    }

    #[tokio::test]
    async fn stream_open_close_and_end() {
        let mut c = DuplexClient::start(fake_mode()).await;
        c.init().await;
        let s = c
            .call(
                "stream.open",
                json!({"deviceId":"fake:CAM-0001","stream":"sub","prefer":["rtsp"]}),
            )
            .await;
        assert_eq!(s["sessionId"], "s-1");
        assert_eq!(s["kind"], "rtsp");
        assert_eq!(s["codec"], "h264");
        assert_eq!(s["url"], "rtsp://127.0.0.1:8554/fake1-sub");
        assert!(s["expiresAt"].as_str().unwrap().ends_with('Z'));
        let err = c
            .call_err(
                "stream.open",
                json!({"deviceId":"fake:CAM-0001","stream":"main","prefer":["hls"]}),
            )
            .await;
        assert_eq!(err.code, -32010);
        c.notify("$/fake.endStream", json!({"sessionId":"s-1"}))
            .await;
        let (m, p) = c.notification(Duration::from_secs(1)).await.unwrap();
        assert_eq!(m, "stream.ended");
        assert_eq!(p, json!({"sessionId":"s-1","reason":"test"}));
        for _ in 0..2 {
            assert_eq!(
                c.call("stream.close", json!({"sessionId":"s-1"})).await,
                Value::Null
            );
        }
    }

    #[tokio::test]
    async fn refresh_credentials_rotates_the_token() {
        let mut c = DuplexClient::start(fake_mode()).await;
        c.init().await;
        c.notify("$/fake.refreshCredentials", json!({"accountId":"acc-1"}))
            .await;
        let (m, p) = c.notification(Duration::from_secs(1)).await.unwrap();
        assert_eq!(m, "account.credentialsUpdated");
        assert_eq!(p["accountId"], "acc-1");
        assert_eq!(p["credentials"]["token"]["secret"], "FAKE-TOKEN-2");
        let ok = c
            .call(
                "account.connect",
                json!({"accountId":"acc-1","credentials":{"token":{"secret":"FAKE-TOKEN-2"}}}),
            )
            .await;
        assert_eq!(ok, Value::Null);
    }

    #[tokio::test]
    async fn absent_capabilities_yield_not_supported() {
        let mut c = DuplexClient::start(Faults::default()).await;
        c.init().await;
        for (m, p) in [
            ("ptz.presets.list", json!({"deviceId":"fake:CAM-0001"})),
            ("snapshot.get", json!({"deviceId":"fake:CAM-0001"})),
            ("events.subscribe", json!({"deviceId":"fake:CAM-0001"})),
            ("audio.talk.open", json!({"deviceId":"fake:CAM-0001"})),
            ("playback.list", json!({"deviceId":"fake:CAM-0001"})),
        ] {
            assert_eq!(c.call_err(m, p).await.code, -32010, "{m}");
        }
    }

    #[tokio::test]
    async fn invalid_json_gets_parse_error_and_bridge_survives() {
        let mut c = DuplexClient::start(Faults::default()).await;
        write_frame(&mut c.w, b"{not json").await.unwrap();
        match c.next_message().await {
            Message::ErrorResponse { id, error } => {
                assert_eq!(id, Id::Null);
                assert_eq!(error.code, -32700);
            }
            other => panic!("unexpected {other:?}"),
        }
        assert_eq!(c.call("$/ping", json!({})).await, json!({}));
    }

    #[tokio::test]
    async fn shutdown_then_exit_ends_with_exit() {
        let mut c = DuplexClient::start(Faults::default()).await;
        c.init().await;
        assert_eq!(c.call("shutdown", Value::Null).await, Value::Null);
        c.notify("exit", Value::Null).await;
        assert_eq!(c.finish().await, ServeExit::Exit);
    }

    #[tokio::test]
    async fn eof_ends_serve() {
        let mut c = DuplexClient::start(Faults::default()).await;
        c.init().await;
        use tokio::io::AsyncWriteExt;
        c.w.shutdown().await.unwrap();
        assert_eq!(c.finish().await, ServeExit::Eof);
    }

    #[tokio::test]
    async fn crash_after_counts_inbound_messages() {
        let mut c = DuplexClient::start(Faults {
            crash_after: Some(2),
            ..Faults::default()
        })
        .await;
        c.init().await;
        c.notify("initialized", json!({})).await;
        assert_eq!(c.finish().await, ServeExit::Crash);
    }

    #[tokio::test]
    async fn stdout_garbage_comes_before_the_first_response() {
        let mut c = DuplexClient::start(Faults {
            stdout_garbage: true,
            ..Faults::default()
        })
        .await;
        let msg = Message::Request {
            id: Id::Num(1),
            method: "$/ping".into(),
            params: Some(json!({})),
        };
        c.send(&msg).await;
        let mut head = [0u8; 11];
        c.r.read_exact(&mut head).await.unwrap();
        assert_eq!(&head, faults::STDOUT_GARBAGE);
    }

    #[tokio::test]
    async fn hang_stops_replying_after_initialize() {
        let mut c = DuplexClient::start(Faults {
            hang: true,
            ..Faults::default()
        })
        .await;
        c.init().await;
        c.next_id += 1;
        let msg = Message::Request {
            id: Id::Num(c.next_id),
            method: "$/ping".into(),
            params: Some(json!({})),
        };
        c.send(&msg).await;
        assert!(
            timeout(Duration::from_millis(300), read_frame(&mut c.r))
                .await
                .is_err()
        );
    }

    #[tokio::test(start_paused = true)]
    async fn slow_ping_is_answered_after_the_delay_and_concurrently() {
        let mut c = DuplexClient::start(Faults {
            slow_ping: true,
            ..Faults::default()
        })
        .await;
        c.init().await;
        let started = tokio::time::Instant::now();
        // The ping reply only arrives after the delay, while other calls are answered meanwhile.
        let ping = Message::Request {
            id: Id::Str("p".into()),
            method: "$/ping".into(),
            params: Some(json!({})),
        };
        c.send(&ping).await;
        let devs = c.call("devices.list", json!({})).await;
        assert!(devs["devices"].is_array());
        assert!(started.elapsed() < faults::SLOW_PING_DELAY);
        // Read the wire directly: next_message's own 5 s timeout is shorter than the delay.
        let frame = timeout(Duration::from_secs(30), read_frame(&mut c.r))
            .await
            .expect("ping answered in time")
            .unwrap()
            .expect("bridge did not close stdout");
        match Message::parse(&frame).unwrap() {
            Message::Response { id, result } => {
                assert_eq!(id, Id::Str("p".into()));
                assert_eq!(result, json!({}));
            }
            other => panic!("unexpected message {other:?}"),
        }
        assert!(started.elapsed() >= faults::SLOW_PING_DELAY);
    }
}
