//! Owner: T13. JSON-RPC client over a bridge's stdio (bp §3, §12).
//!
//! One reader task parses frames and routes responses to waiting calls; one writer task
//! writes frames with a stall timeout. Protocol violations are reported on the inbound
//! channel, followed by `Closed`; the supervisor decides what to do with the process.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use camdeck_core::error::Error;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::io::{AsyncRead, AsyncWrite, BufReader};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio::time::Instant;

use super::errors::map_rpc_error;
use crate::proto::codes;
use crate::proto::framing::{FrameError, MAX_FRAME, read_frame, write_frame};
use crate::proto::message::{Id, Message, RpcError};

/// Queue depth of frames waiting for the writer, and of inbound events.
const CHANNEL_DEPTH: usize = 64;

/// Connection limits (bp §3, §12).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub max_frame: usize,
    pub max_outstanding: usize,
    /// A frame write blocked this long is a violation (the bridge stopped reading stdin).
    pub write_timeout: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_frame: MAX_FRAME,
            max_outstanding: 64,
            write_timeout: Duration::from_secs(5),
        }
    }
}

/// Events from the bridge other than responses.
#[derive(Clone, Debug, PartialEq)]
pub enum Inbound {
    Notification(String, Value),
    /// The bridge broke the protocol; `Closed` follows.
    Violation(String),
    /// The connection is gone; no more events follow.
    Closed,
}

/// Default per-method call timeout (bp §3).
pub fn default_timeout(method: &str) -> Duration {
    match method {
        "initialize" => Duration::from_secs(10),
        "stream.open" | "playback.open" => Duration::from_secs(15),
        "playback.list" => Duration::from_secs(60),
        m if m.starts_with("login.") => Duration::from_secs(60),
        _ => Duration::from_secs(10),
    }
}

type Reply = Result<Value, Error>;

struct Pending {
    method: String,
    tx: oneshot::Sender<Reply>,
}

/// State shared with the I/O tasks.
struct Shared {
    pending: Mutex<HashMap<i64, Pending>>,
    last_inbound: Mutex<Instant>,
    closed: AtomicBool,
    events: mpsc::Sender<Inbound>,
    /// Notifications dropped because nobody drains the events channel (BR-03). Used to
    /// rate-limit the warning log instead of one line per drop.
    dropped_notifications: AtomicU64,
}

impl Shared {
    fn pending(&self) -> MutexGuard<'_, HashMap<i64, Pending>> {
        self.pending.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Ends the connection once: reports `violation` (if any) and `Closed`, and fails every
    /// waiting call. Never waits on a full inbound channel: what does not fit now is handed to
    /// a task that delivers it, in order, once the consumer drains (BR-03).
    async fn shut(&self, violation: Option<String>) {
        if self.closed.swap(true, Ordering::SeqCst) {
            return;
        }
        let waiting: Vec<Pending> = self.pending().drain().map(|(_, p)| p).collect();
        for p in waiting {
            let _ = p.tx.send(Err(closed_error()));
        }
        let mut events = Vec::with_capacity(2);
        if let Some(v) = violation {
            tracing::warn!(violation = %v, "bridge protocol violation");
            events.push(Inbound::Violation(v));
        }
        events.push(Inbound::Closed);
        let mut events = events.into_iter();
        while let Some(event) = events.next() {
            match self.events.try_send(event) {
                Ok(()) => {}
                Err(mpsc::error::TrySendError::Closed(_)) => return,
                Err(mpsc::error::TrySendError::Full(event)) => {
                    let tx = self.events.clone();
                    tokio::spawn(async move {
                        for event in std::iter::once(event).chain(events) {
                            if tx.send(event).await.is_err() {
                                return;
                            }
                        }
                    });
                    return;
                }
            }
        }
    }
}

fn closed_error() -> Error {
    Error::Io("bridge connection closed".into())
}

struct Inner {
    shared: Arc<Shared>,
    out: mpsc::Sender<Vec<u8>>,
    next_id: AtomicI64,
    limits: Limits,
    tasks: [JoinHandle<()>; 2],
}

impl Drop for Inner {
    fn drop(&mut self) {
        for t in &self.tasks {
            t.abort();
        }
    }
}

/// A JSON-RPC client for one bridge connection. Clones share the connection; the I/O tasks
/// stop when the last clone is dropped.
#[derive(Clone)]
pub struct RpcClient {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for RpcClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RpcClient")
            .field("closed", &self.inner.shared.closed.load(Ordering::SeqCst))
            .finish_non_exhaustive()
    }
}

impl RpcClient {
    /// Starts the I/O tasks on `(stdout, stdin)` of the bridge. Must run inside a runtime.
    pub fn start<R, W>(child_io: (R, W), limits: Limits) -> (RpcClient, mpsc::Receiver<Inbound>)
    where
        R: AsyncRead + Send + Unpin + 'static,
        W: AsyncWrite + Send + Unpin + 'static,
    {
        let (reader, writer) = child_io;
        let (events_tx, events_rx) = mpsc::channel(CHANNEL_DEPTH);
        let (out_tx, out_rx) = mpsc::channel(CHANNEL_DEPTH);
        let shared = Arc::new(Shared {
            pending: Mutex::new(HashMap::new()),
            last_inbound: Mutex::new(Instant::now()),
            closed: AtomicBool::new(false),
            events: events_tx,
            dropped_notifications: AtomicU64::new(0),
        });
        let read_task = tokio::spawn(read_loop(
            BufReader::new(reader),
            Arc::clone(&shared),
            out_tx.clone(),
            limits,
        ));
        let write_task = tokio::spawn(write_loop(writer, out_rx, Arc::clone(&shared), limits));
        let inner = Inner {
            shared,
            out: out_tx,
            next_id: AtomicI64::new(1),
            limits,
            tasks: [read_task, write_task],
        };
        (
            RpcClient {
                inner: Arc::new(inner),
            },
            events_rx,
        )
    }

    /// Calls `method` and waits for its result at most `timeout`.
    ///
    /// Errors: the mapped bridge error; `Timeout` (only this call fails); `Internal` when
    /// `max_outstanding` calls are already waiting (nothing is sent); `Io` when the
    /// connection is closed; `Protocol` when the result does not deserialize as `R`.
    pub async fn call<P: Serialize, R: DeserializeOwned>(
        &self,
        method: &str,
        params: P,
        timeout: Duration,
    ) -> Result<R, Error> {
        let body = self.request_body(method, params)?;
        let shared = &self.inner.shared;
        let id = self.inner.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        {
            let mut pending = shared.pending();
            if shared.closed.load(Ordering::SeqCst) {
                return Err(closed_error());
            }
            if pending.len() >= self.inner.limits.max_outstanding {
                return Err(Error::Internal(format!(
                    "{method}: more than {} outstanding requests",
                    self.inner.limits.max_outstanding
                )));
            }
            pending.insert(
                id,
                Pending {
                    method: method.to_owned(),
                    tx,
                },
            );
        }
        let _cleanup = PendingCleanup { shared, id };
        let body = body(Id::Num(id));
        let outcome = tokio::time::timeout(timeout, async {
            self.inner
                .out
                .send(body)
                .await
                .map_err(|_| closed_error())?;
            rx.await.map_err(|_| closed_error())?
        })
        .await;
        match outcome {
            Err(_) => Err(Error::Timeout),
            Ok(Err(e)) => Err(e),
            Ok(Ok(v)) => serde_json::from_value(v).map_err(|e| {
                // Never format `e` itself: serde's "invalid type" messages quote the
                // offending value, which may be a bridge-supplied secret (BR-01).
                Error::Protocol(format!(
                    "{method}: result does not match schema ({:?} at line {} column {})",
                    e.classify(),
                    e.line(),
                    e.column()
                ))
            }),
        }
    }

    /// Sends a notification without waiting. Fails if the writer queue is full or closed.
    pub fn notify<P: Serialize>(&self, method: &str, params: P) -> Result<(), Error> {
        let params = params_value(method, params)?;
        let body = Message::Notification {
            method: method.to_owned(),
            params,
        }
        .to_vec();
        self.inner.out.try_send(body).map_err(|e| match e {
            mpsc::error::TrySendError::Full(_) => {
                Error::Io(format!("{method}: bridge write queue full"))
            }
            mpsc::error::TrySendError::Closed(_) => closed_error(),
        })
    }

    /// When the last frame (of any kind) arrived from the bridge.
    pub fn last_inbound(&self) -> Instant {
        *self
            .inner
            .shared
            .last_inbound
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether a `login.*` call is waiting for its result.
    pub fn login_outstanding(&self) -> bool {
        self.inner
            .shared
            .pending()
            .values()
            .any(|p| p.method.starts_with("login."))
    }

    /// Whether the connection has ended.
    pub fn is_closed(&self) -> bool {
        self.inner.shared.closed.load(Ordering::SeqCst)
    }

    fn request_body<P: Serialize>(
        &self,
        method: &str,
        params: P,
    ) -> Result<impl FnOnce(Id) -> Vec<u8>, Error> {
        let params = params_value(method, params)?;
        let method = method.to_owned();
        Ok(move |id| Message::Request { id, method, params }.to_vec())
    }
}

/// `null` params are omitted from the wire.
fn params_value<P: Serialize>(method: &str, params: P) -> Result<Option<Value>, Error> {
    match serde_json::to_value(params) {
        Ok(Value::Null) => Ok(None),
        Ok(v) => Ok(Some(v)),
        Err(e) => Err(Error::Internal(format!("{method}: params: {e}"))),
    }
}

/// Removes a call's pending entry when the call ends for any reason (result, timeout,
/// cancellation).
struct PendingCleanup<'a> {
    shared: &'a Shared,
    id: i64,
}

impl Drop for PendingCleanup<'_> {
    fn drop(&mut self) {
        self.shared.pending().remove(&self.id);
    }
}

async fn read_loop<R: AsyncRead + Unpin>(
    mut r: BufReader<R>,
    shared: Arc<Shared>,
    out: mpsc::Sender<Vec<u8>>,
    limits: Limits,
) {
    let violation = loop {
        let body = match read_frame(&mut r).await {
            Ok(Some(body)) => body,
            Ok(None) => break None,
            Err(FrameError::Io(e)) => {
                tracing::debug!(%e, "bridge stdout ended");
                break None;
            }
            // `BadHeader` quotes the offending stdout line, which may carry a secret.
            Err(FrameError::BadHeader(_)) => break Some("bad frame: malformed header".into()),
            Err(e) => break Some(format!("bad frame: {e}")),
        };
        *shared
            .last_inbound
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Instant::now();
        if body.len() > limits.max_frame {
            break Some(format!(
                "frame of {} bytes exceeds the {}-byte limit",
                body.len(),
                limits.max_frame
            ));
        }
        let msg = match Message::parse(&body) {
            Ok(msg) => msg,
            Err(e) => break Some(format!("bad message: {}", e.message)),
        };
        match msg {
            Message::Response { id, result } => complete(&shared, &id, Ok(result)),
            // The bridge could not parse a frame we sent: a protocol violation (bp §10). The
            // message text is bridge-supplied and left out. Any other null-id error (for
            // example -32601 for a notification) is never a violation and is ignored.
            Message::ErrorResponse {
                id: Id::Null,
                error,
            } => {
                if matches!(
                    error.code,
                    codes::PARSE_ERROR | codes::INVALID_REQUEST | codes::INVALID_PARAMS
                ) {
                    break Some(format!(
                        "bridge rejected a host frame (error {}, id null)",
                        error.code
                    ));
                }
                tracing::debug!(code = error.code, "error reply with a null id ignored");
            }
            Message::ErrorResponse { id, error } => complete(&shared, &id, Err(error)),
            Message::Notification { method, params } => {
                let params = params.unwrap_or(Value::Null);
                // Never await here: a full channel must not stop responses (BR-03).
                match shared
                    .events
                    .try_send(Inbound::Notification(method, params))
                {
                    Ok(()) => {}
                    Err(mpsc::error::TrySendError::Full(_)) => note_dropped_notification(&shared),
                    Err(mpsc::error::TrySendError::Closed(_)) => {
                        tracing::debug!("inbound receiver dropped; notification discarded");
                    }
                }
            }
            Message::Request { id, method, .. } => {
                tracing::debug!(%method, "bridge sent a request; answering method not found");
                let reply = Message::ErrorResponse {
                    id,
                    error: RpcError::new(
                        codes::METHOD_NOT_FOUND,
                        format!("method not found: {method}"),
                    ),
                };
                if out.send(reply.to_vec()).await.is_err() {
                    break None;
                }
            }
        }
    };
    shared.shut(violation).await;
}

/// Counts a notification dropped because the inbound channel is full. Warns on the 1st, 2nd,
/// 4th, 8th, ... drop so a flood cannot flood the log; the warning carries no payload.
fn note_dropped_notification(shared: &Shared) {
    let dropped = shared.dropped_notifications.fetch_add(1, Ordering::Relaxed) + 1;
    if dropped.is_power_of_two() {
        tracing::warn!(
            dropped,
            "inbound event queue full; bridge notifications dropped"
        );
    }
}

fn complete(shared: &Shared, id: &Id, reply: Result<Value, RpcError>) {
    let Id::Num(n) = id else {
        tracing::debug!(?id, "response with a non-numeric id ignored");
        return;
    };
    let Some(p) = shared.pending().remove(n) else {
        tracing::debug!(id = n, "response for an unknown or expired id ignored");
        return;
    };
    let reply = reply.map_err(|e| map_rpc_error(&e, &p.method));
    let _ = p.tx.send(reply);
}

async fn write_loop<W: AsyncWrite + Unpin>(
    mut w: W,
    mut frames: mpsc::Receiver<Vec<u8>>,
    shared: Arc<Shared>,
    limits: Limits,
) {
    while let Some(body) = frames.recv().await {
        match tokio::time::timeout(limits.write_timeout, write_frame(&mut w, &body)).await {
            Ok(Ok(())) => {}
            Ok(Err(e)) => {
                tracing::debug!(%e, "bridge stdin write failed");
                shared.shut(None).await;
                return;
            }
            Err(_) => {
                shared
                    .shut(Some(format!(
                        "stdin write blocked for {} s",
                        limits.write_timeout.as_secs()
                    )))
                    .await;
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use camdeck_core::caps::CapabilityKind;
    use serde_json::json;
    use tokio::io::{AsyncWriteExt, DuplexStream, ReadHalf, WriteHalf, duplex, split};

    struct Peer {
        r: BufReader<ReadHalf<DuplexStream>>,
        w: WriteHalf<DuplexStream>,
    }

    impl Peer {
        async fn read(&mut self) -> Message {
            let body = read_frame(&mut self.r).await.unwrap().unwrap();
            Message::parse(&body).unwrap()
        }

        async fn send(&mut self, msg: Message) {
            write_frame(&mut self.w, &msg.to_vec()).await.unwrap();
        }
    }

    fn connect(limits: Limits) -> (RpcClient, mpsc::Receiver<Inbound>, Peer) {
        let (ours, theirs) = duplex(1 << 16);
        let (r, w) = split(ours);
        let (client, inbound) = RpcClient::start((r, w), limits);
        let (pr, pw) = split(theirs);
        let peer = Peer {
            r: BufReader::new(pr),
            w: pw,
        };
        (client, inbound, peer)
    }

    fn request_parts(m: Message) -> (Id, String) {
        match m {
            Message::Request { id, method, .. } => (id, method),
            other => panic!("expected a request, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn rpc_call_roundtrip_and_error_mapping() {
        let (client, _inbound, mut peer) = connect(Limits::default());
        let c = client.clone();
        let call = tokio::spawn(async move {
            c.call::<_, Value>("ping", json!({"n": 1}), Duration::from_secs(5))
                .await
        });
        let (id, method) = request_parts(peer.read().await);
        assert_eq!(method, "ping");
        peer.send(Message::Response {
            id,
            result: json!({"ok": true}),
        })
        .await;
        assert_eq!(call.await.unwrap().unwrap(), json!({"ok": true}));

        let c = client.clone();
        let call = tokio::spawn(async move {
            c.call::<_, Value>("ptz.move", (), Duration::from_secs(5))
                .await
        });
        let (id, _) = request_parts(peer.read().await);
        peer.send(Message::ErrorResponse {
            id,
            error: RpcError::new(codes::METHOD_NOT_FOUND, "nope"),
        })
        .await;
        assert_eq!(
            call.await.unwrap(),
            Err(Error::NotSupported {
                capability: CapabilityKind::Ptz
            })
        );
    }

    #[tokio::test]
    async fn rpc_timeout_fails_only_that_call() {
        let (client, _inbound, mut peer) = connect(Limits::default());
        let c1 = client.clone();
        let first = tokio::spawn(async move {
            c1.call::<_, Value>("login.start", (), Duration::from_millis(300))
                .await
        });
        let (id1, m1) = request_parts(peer.read().await);
        assert_eq!(m1, "login.start");
        assert!(client.login_outstanding());
        let c2 = client.clone();
        let second =
            tokio::spawn(async move { c2.call::<_, Value>("b", (), Duration::from_secs(5)).await });
        let (id2, _) = request_parts(peer.read().await);
        peer.send(Message::Response {
            id: id2,
            result: json!(2),
        })
        .await;
        assert_eq!(second.await.unwrap().unwrap(), json!(2));
        assert_eq!(first.await.unwrap(), Err(Error::Timeout));
        assert!(!client.login_outstanding());
        // A late answer for the expired call is ignored and the connection stays usable.
        peer.send(Message::Response {
            id: id1,
            result: json!(1),
        })
        .await;
        let c3 = client.clone();
        let third =
            tokio::spawn(async move { c3.call::<_, u32>("c", (), Duration::from_secs(5)).await });
        let (id3, _) = request_parts(peer.read().await);
        peer.send(Message::Response {
            id: id3,
            result: json!(3),
        })
        .await;
        assert_eq!(third.await.unwrap(), Ok(3));
    }

    #[tokio::test]
    async fn rpc_oversize_frame_is_violation() {
        let (client, mut inbound, mut peer) = connect(Limits::default());
        let c = client.clone();
        let call =
            tokio::spawn(async move { c.call::<_, Value>("x", (), Duration::from_secs(5)).await });
        peer.read().await;
        peer.w
            .write_all(format!("Content-Length: {}\r\n\r\n", 5 * 1024 * 1024).as_bytes())
            .await
            .unwrap();
        assert!(matches!(inbound.recv().await, Some(Inbound::Violation(_))));
        assert_eq!(inbound.recv().await, Some(Inbound::Closed));
        assert_eq!(call.await.unwrap(), Err(closed_error()));
        assert!(client.is_closed());
        assert_eq!(
            client
                .call::<_, Value>("y", (), Duration::from_secs(1))
                .await,
            Err(closed_error())
        );
    }

    #[tokio::test]
    async fn rpc_garbage_and_invalid_json_are_violations() {
        let (_client, mut inbound, mut peer) = connect(Limits::default());
        peer.w.write_all(b"hello from println!\n").await.unwrap();
        assert!(matches!(inbound.recv().await, Some(Inbound::Violation(_))));
        assert_eq!(inbound.recv().await, Some(Inbound::Closed));

        let (_client, mut inbound, mut peer) = connect(Limits::default());
        write_frame(&mut peer.w, b"{not json").await.unwrap();
        assert!(matches!(inbound.recv().await, Some(Inbound::Violation(_))));
    }

    #[tokio::test]
    async fn rpc_65th_outstanding_is_rejected() {
        let (client, _inbound, mut peer) = connect(Limits::default());
        let mut calls = Vec::new();
        for i in 0..64 {
            let c = client.clone();
            calls.push(tokio::spawn(async move {
                c.call::<_, Value>(&format!("m{i}"), (), Duration::from_secs(30))
                    .await
            }));
        }
        for _ in 0..64 {
            peer.read().await;
        }
        let r = client
            .call::<_, Value>("m64", (), Duration::from_secs(30))
            .await;
        assert!(matches!(r, Err(Error::Internal(_))), "{r:?}");
        let nothing = tokio::time::timeout(Duration::from_millis(200), peer.read()).await;
        assert!(nothing.is_err(), "the 65th call must not be written");
        for c in calls {
            c.abort();
        }
    }

    #[tokio::test]
    async fn inbound_request_gets_method_not_found() {
        let (_client, mut inbound, mut peer) = connect(Limits::default());
        peer.send(Message::Request {
            id: Id::Num(7),
            method: "x".into(),
            params: None,
        })
        .await;
        match peer.read().await {
            Message::ErrorResponse { id, error } => {
                assert_eq!(id, Id::Num(7));
                assert_eq!(error.code, codes::METHOD_NOT_FOUND);
            }
            other => panic!("unexpected {other:?}"),
        }
        peer.send(Message::Notification {
            method: "device.changed".into(),
            params: Some(json!({"id": "d"})),
        })
        .await;
        // The request never reached Inbound: the first event is the notification.
        assert_eq!(
            inbound.recv().await,
            Some(Inbound::Notification(
                "device.changed".into(),
                json!({"id": "d"})
            ))
        );
    }

    #[tokio::test]
    async fn rpc_blocked_stdin_is_violation() {
        let (ours, theirs) = duplex(64);
        let (r, w) = split(ours);
        let limits = Limits {
            write_timeout: Duration::from_millis(200),
            ..Limits::default()
        };
        let (client, mut inbound) = RpcClient::start((r, w), limits);
        let big = "x".repeat(4096);
        let r = client
            .call::<_, Value>("x", json!([big]), Duration::from_secs(5))
            .await;
        assert_eq!(r, Err(closed_error()));
        assert!(matches!(inbound.recv().await, Some(Inbound::Violation(_))));
        assert_eq!(inbound.recv().await, Some(Inbound::Closed));
        drop(theirs);
    }

    #[tokio::test]
    async fn rpc_last_inbound_advances_and_notify_writes() {
        let (client, _inbound, mut peer) = connect(Limits::default());
        let before = client.last_inbound();
        tokio::time::sleep(Duration::from_millis(20)).await;
        client.notify("cancel", json!({"id": 1})).unwrap();
        match peer.read().await {
            Message::Notification { method, params } => {
                assert_eq!(method, "cancel");
                assert_eq!(params, Some(json!({"id": 1})));
            }
            other => panic!("unexpected {other:?}"),
        }
        peer.send(Message::Notification {
            method: "log".into(),
            params: None,
        })
        .await;
        tokio::time::timeout(Duration::from_secs(5), async {
            while client.last_inbound() <= before {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();
    }

    #[test]
    fn default_timeouts() {
        assert_eq!(default_timeout("initialize"), Duration::from_secs(10));
        assert_eq!(default_timeout("stream.open"), Duration::from_secs(15));
        assert_eq!(default_timeout("playback.open"), Duration::from_secs(15));
        assert_eq!(default_timeout("playback.list"), Duration::from_secs(60));
        assert_eq!(default_timeout("login.poll"), Duration::from_secs(60));
        assert_eq!(default_timeout("ptz.move"), Duration::from_secs(10));
    }

    // ---- Regression tests for review findings BR-01, BR-03, BR-11 ----

    /// BR-01: a malformed result must not echo bridge-supplied values (here a secret sent as a
    /// bare string instead of `{"secret": ".."}`) into the error text.
    #[tokio::test]
    async fn rpc_result_type_error_does_not_leak_secret() {
        use crate::proto::methods::StreamOpenResult;
        const SENTINEL: &str = "FAKE-SENTINEL-PW";
        let (client, _inbound, mut peer) = connect(Limits::default());
        let c = client.clone();
        let call = tokio::spawn(async move {
            c.call::<_, StreamOpenResult>("stream.open", (), Duration::from_secs(5))
                .await
        });
        let (id, _) = request_parts(peer.read().await);
        peer.send(Message::Response {
            id,
            result: json!({
                "sessionId": "s",
                "kind": "rtsp",
                "url": "rtsp://h/x",
                "codec": "h264",
                "auth": {"username": "admin", "secret": SENTINEL}
            }),
        })
        .await;
        let err = call.await.unwrap().unwrap_err();
        assert!(matches!(err, Error::Protocol(_)), "{err:?}");
        assert!(!err.to_string().contains(SENTINEL), "Display: {err}");
        assert!(!format!("{err:?}").contains(SENTINEL), "Debug: {err:?}");
    }

    /// BR-03: nobody drains the events receiver; a response queued behind more notifications
    /// than the events channel holds must still complete its call.
    #[tokio::test]
    async fn rpc_response_not_blocked_by_undrained_notifications() {
        let (client, _inbound, mut peer) = connect(Limits::default());
        let c = client.clone();
        let ping = tokio::spawn(async move {
            c.call::<_, Value>("$/ping", (), Duration::from_secs(2))
                .await
        });
        let (id, method) = request_parts(peer.read().await);
        assert_eq!(method, "$/ping");
        for i in 0..=CHANNEL_DEPTH {
            peer.send(Message::Notification {
                method: "event".into(),
                params: Some(json!({ "seq": i })),
            })
            .await;
        }
        peer.send(Message::Response {
            id,
            result: json!({}),
        })
        .await;
        assert_eq!(ping.await.unwrap(), Ok(json!({})));
    }

    /// BR-03: when the bridge closes while the events channel is full, `Closed` is still
    /// delivered once the consumer drains, after the notifications that fit.
    #[tokio::test]
    async fn rpc_closed_delivered_after_full_channel() {
        let (client, mut inbound, mut peer) = connect(Limits::default());
        for i in 0..CHANNEL_DEPTH + 10 {
            peer.send(Message::Notification {
                method: "event".into(),
                params: Some(json!({ "seq": i })),
            })
            .await;
        }
        drop(peer);
        tokio::time::timeout(Duration::from_secs(2), async {
            while !client.is_closed() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("client closes on EOF");
        let mut seen = 0;
        let last = tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                match inbound.recv().await {
                    Some(Inbound::Notification(..)) => seen += 1,
                    other => return other,
                }
            }
        })
        .await
        .expect("Closed arrives");
        assert_eq!(last, Some(Inbound::Closed));
        assert_eq!(seen, CHANNEL_DEPTH);
    }

    /// BR-11: an error reply with `id: null` and a JSON-RPC standard code (-32700/-32600/-32602)
    /// means the bridge could not parse a well-formed host frame: a protocol violation (bp §10).
    /// It must be reported (`Violation`, then `Closed`) and must fail the waiting call at once
    /// instead of leaving it to time out.
    #[tokio::test]
    async fn rpc_null_id_parse_error_is_violation_and_fails_pending_call() {
        let (client, mut inbound, mut peer) = connect(Limits::default());
        let c = client.clone();
        let call = tokio::spawn(async move {
            c.call::<_, Value>("login.submit", (), Duration::from_secs(2))
                .await
        });
        peer.read().await;
        peer.send(Message::ErrorResponse {
            id: Id::Null,
            error: RpcError::new(codes::PARSE_ERROR, "parse error"),
        })
        .await;
        let first = tokio::time::timeout(Duration::from_millis(500), inbound.recv()).await;
        assert!(
            matches!(first, Ok(Some(Inbound::Violation(_)))),
            "{first:?}"
        );
        assert_eq!(inbound.recv().await, Some(Inbound::Closed));
        let r = tokio::time::timeout(Duration::from_millis(500), call)
            .await
            .expect("the pending call must fail promptly")
            .unwrap();
        assert_eq!(r, Err(closed_error()));
        assert!(client.is_closed());
    }

    /// BR-11 guard: `-32601` with `id: null` (a bridge answering a notification) is never a
    /// protocol violation (bp §10); it is logged and ignored, and calls keep working.
    #[tokio::test]
    async fn rpc_null_id_method_not_found_is_ignored() {
        let (client, _inbound, mut peer) = connect(Limits::default());
        let c = client.clone();
        let call =
            tokio::spawn(async move { c.call::<_, u32>("a", (), Duration::from_secs(2)).await });
        let (id, _) = request_parts(peer.read().await);
        peer.send(Message::ErrorResponse {
            id: Id::Null,
            error: RpcError::new(codes::METHOD_NOT_FOUND, "nope"),
        })
        .await;
        peer.send(Message::Response {
            id,
            result: json!(7),
        })
        .await;
        assert_eq!(call.await.unwrap(), Ok(7));
        assert!(!client.is_closed());
    }
}
