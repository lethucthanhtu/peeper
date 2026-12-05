//! The request loop, the single writer and `initialize`.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, OnceLock};

use camdeck_bridge::proto::codes::INCOMPATIBLE;
use camdeck_bridge::proto::framing::{read_frame, write_frame};
use camdeck_bridge::proto::message::{Id, Message, RpcError};
use camdeck_bridge::proto::methods::{self as m, negotiate_features};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncWrite, BufReader};
use tokio::sync::Mutex;

use crate::log::log;
use crate::{invalid_params, parse};

/// A boxed, `Send` future.
pub type BoxFut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// `bridge` in the `initialize` result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeIdentity {
    /// The bridge id; must match `id` in `bridge.toml`.
    pub id: String,
    /// The name shown to the user.
    pub name: String,
    /// The bridge build, usually `env!("CARGO_PKG_VERSION")`.
    pub version: String,
}

/// One request, without its id (the SDK pairs the reply with it).
#[derive(Debug, Clone)]
pub struct Request {
    /// The method name.
    pub method: String,
    /// The params; `Null` when the request had none.
    pub params: Value,
}

impl Request {
    /// Typed params with the SDK's fixed error text (see [`crate::parse`]).
    pub fn parse<T: DeserializeOwned>(&self) -> Result<T, RpcError> {
        parse(&self.method, self.params.clone())
    }
}

/// A handler's outcome: the reply, and optional work to run right after the reply is
/// written (for example the notifications that follow `account.connect`).
pub struct Reply {
    /// The result or error sent back.
    pub result: Result<Value, RpcError>,
    /// Runs after the reply is on the wire.
    pub then: Option<BoxFut<'static, ()>>,
}

impl Reply {
    /// A reply with no follow-up.
    pub fn new(result: Result<Value, RpcError>) -> Self {
        Self { result, then: None }
    }

    /// Adds work to run after the reply is written.
    pub fn then(mut self, follow: BoxFut<'static, ()>) -> Self {
        self.then = Some(follow);
        self
    }
}

impl From<Result<Value, RpcError>> for Reply {
    fn from(result: Result<Value, RpcError>) -> Self {
        Self::new(result)
    }
}

/// A bridge: what it is, what it can do, and its handlers.
///
/// The SDK answers `initialize`, `shutdown`, `$/ping` and the `exit` notification itself;
/// every other request reaches [`Bridge::handle`], which answers a method it does not know
/// with [`crate::method_not_found`].
pub trait Bridge: Send + Sync + 'static {
    /// `bridge` in the `initialize` result.
    fn identity(&self) -> BridgeIdentity;

    /// The newest protocol version spoken, `MAJOR.MINOR`. A core that offers only older
    /// minors of the same major gets the newest of those.
    fn protocol_version(&self) -> &'static str {
        "1.3"
    }

    /// `capabilities` in the `initialize` result (bp section 4.1).
    fn capabilities(&self) -> Value;

    /// The optional features this bridge can use (`proto::methods::FEATURE_*`). The
    /// `initialize` reply echoes the ones the core also offered; read them with
    /// [`Peer::has_feature`]. Never send a notification or field gated by a feature the
    /// core did not offer.
    fn features(&self) -> &'static [&'static str] {
        &[]
    }

    /// Answers one request. Runs on its own task.
    fn handle(self: Arc<Self>, req: Request) -> BoxFut<'static, Reply>;

    /// `shutdown`: stop everything that moves or streams (cameras, sessions). The reply
    /// is `null` once this returns.
    fn shutdown(&self) -> BoxFut<'_, ()> {
        Box::pin(async {})
    }

    /// Runs once when the loop ends (`exit`, EOF or a bad frame), before [`serve`]
    /// returns. The default calls [`Bridge::shutdown`].
    fn stop(&self) -> BoxFut<'_, ()> {
        self.shutdown()
    }
}

/// The core on the other end: one lock around the output, so a reply and the notifications
/// around it never interleave inside a frame, plus the features negotiated at `initialize`.
pub struct Peer {
    w: Mutex<Pin<Box<dyn AsyncWrite + Send>>>,
    features: OnceLock<Vec<String>>,
}

impl Peer {
    fn new(writer: impl AsyncWrite + Send + 'static) -> Self {
        Self {
            w: Mutex::new(Box::pin(writer)),
            features: OnceLock::new(),
        }
    }

    /// Writes `msgs` in order under one lock. A write error is logged; the loop ends when
    /// the core closes stdin.
    pub async fn send(&self, msgs: &[Message]) {
        let mut w = self.w.lock().await;
        for msg in msgs {
            if let Err(e) = write_frame(&mut *w, &msg.to_vec()).await {
                log(
                    "error",
                    "stdout write failed",
                    json!({"error": e.to_string()}),
                );
                return;
            }
        }
    }

    /// Sends one notification.
    pub async fn notify(&self, method: &str, params: Value) {
        self.send(&[Message::Notification {
            method: method.to_owned(),
            params: Some(params),
        }])
        .await;
    }

    /// The features both sides agreed on at `initialize` (empty before it).
    pub fn features(&self) -> &[String] {
        self.features.get().map(Vec::as_slice).unwrap_or_default()
    }

    /// Whether `feature` was negotiated.
    pub fn has_feature(&self, feature: &str) -> bool {
        self.features().iter().any(|f| f == feature)
    }
}

/// Where a bridge's account manager sends notifications. [`Peer`] implements it by writing
/// the notification in order with the replies; a test implements it to record them.
pub trait Notify: Send + Sync + 'static {
    /// Sends one notification.
    fn notify<'a>(&'a self, method: &'static str, params: Value) -> BoxFut<'a, ()>;
}

impl Notify for Peer {
    fn notify<'a>(&'a self, method: &'static str, params: Value) -> BoxFut<'a, ()> {
        Box::pin(Peer::notify(self, method, params))
    }
}

fn reply(id: Id, result: Result<Value, RpcError>) -> Message {
    match result {
        Ok(result) => Message::Response { id, result },
        Err(error) => Message::ErrorResponse { id, error },
    }
}

/// Runs a bridge over `reader`/`writer` until `exit`, EOF or a frame error, then calls
/// [`Bridge::stop`]. `make` builds the bridge around the [`Peer`] it notifies through.
pub async fn serve<R, W, B, F>(reader: R, writer: W, make: F)
where
    R: AsyncRead + Unpin + Send,
    W: AsyncWrite + Unpin + Send + 'static,
    B: Bridge,
    F: FnOnce(Arc<Peer>) -> Arc<B>,
{
    let mut reader = BufReader::new(reader);
    let peer = Arc::new(Peer::new(writer));
    let bridge = make(peer.clone());

    loop {
        let frame = match read_frame(&mut reader).await {
            Ok(Some(frame)) => frame,
            Ok(None) => {
                log("info", "stdin closed", json!({}));
                break;
            }
            Err(e) => {
                log("error", "bad frame", json!({"error": e.to_string()}));
                break;
            }
        };
        match Message::parse(&frame) {
            Err(error) => {
                log("warn", "unparsable message", json!({"code": error.code}));
                peer.send(&[Message::ErrorResponse {
                    id: Id::Null,
                    error,
                }])
                .await;
            }
            Ok(Message::Request { id, method, params }) => {
                log("debug", "request", json!({"method": method}));
                let params = params.unwrap_or(Value::Null);
                if method == m::INITIALIZE {
                    let result = initialize(&*bridge, &peer, &params);
                    peer.send(&[reply(id, result)]).await;
                } else {
                    tokio::spawn(handle(
                        bridge.clone(),
                        peer.clone(),
                        id,
                        Request { method, params },
                    ));
                }
            }
            Ok(Message::Notification { method, .. }) => {
                log("debug", "notification", json!({"method": method}));
                if method == m::EXIT {
                    break;
                }
            }
            Ok(Message::Response { .. } | Message::ErrorResponse { .. }) => {}
        }
    }

    bridge.stop().await;
}

async fn handle<B: Bridge>(bridge: Arc<B>, peer: Arc<Peer>, id: Id, req: Request) {
    let Reply { result, then } = match req.method.as_str() {
        m::PING => Reply::new(Ok(json!({}))),
        m::SHUTDOWN => {
            bridge.shutdown().await;
            Reply::new(Ok(Value::Null))
        }
        _ => bridge.handle(req).await,
    };
    peer.send(&[reply(id, result)]).await;
    if let Some(then) = then {
        then.await;
    }
}

/// `MAJOR.MINOR` as numbers; a part that is not a number counts as 0.
fn version_key(v: &str) -> (u64, u64) {
    let mut parts = v.split('.').map(|p| p.parse().unwrap_or(0));
    (parts.next().unwrap_or(0), parts.next().unwrap_or(0))
}

/// Every version a bridge speaking `ours` answers, newest first: `ours` down to `MAJOR.0`.
fn supported_versions(ours: (u64, u64)) -> Vec<String> {
    (0..=ours.1)
        .rev()
        .map(|minor| format!("{}.{minor}", ours.0))
        .collect()
}

/// `initialize` (bp section 4.1): picks the highest offered version with our MAJOR and
/// answers with the lower of that and ours; echoes the offered features this bridge uses.
fn initialize<B: Bridge>(bridge: &B, peer: &Peer, p: &Value) -> Result<Value, RpcError> {
    let offered = p
        .get("protocolVersions")
        .and_then(Value::as_array)
        .ok_or_else(|| invalid_params("missing protocolVersions"))?;
    let ours = version_key(bridge.protocol_version());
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
        e.data = Some(json!({"supported": supported_versions(ours)}));
        return Err(e);
    };
    let chosen = if best <= ours { best } else { ours };

    // The core's log level for stderr (bp section 4): without it the per-request debug lines
    // used up the bridge's daily log budget. An absent or unknown name keeps the default.
    if let Some(level) = p.get("logLevel").and_then(Value::as_str) {
        crate::log::set_level(level);
    }

    // An absent or malformed list means "none" (ADR-0018); a non-string entry is skipped.
    let offered_features: Vec<&str> = p
        .get("features")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let features = negotiate_features(&offered_features, bridge.features());
    // A second `initialize` does not change what the first agreed on.
    let features = peer.features.get_or_init(|| features).clone();

    let id = bridge.identity();
    let mut result = json!({
        "protocolVersion": format!("{}.{}", chosen.0, chosen.1),
        "bridge": {"id": id.id, "name": id.name, "version": id.version},
        "capabilities": bridge.capabilities(),
    });
    if !features.is_empty() {
        result["features"] = json!(features);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use camdeck_bridge::proto::codes::{INVALID_PARAMS, METHOD_NOT_FOUND};
    use tokio::io::{AsyncWriteExt, DuplexStream, duplex};

    use super::*;
    use crate::method_not_found;

    #[derive(Default)]
    struct Echo {
        shutdowns: AtomicUsize,
        peer: OnceLock<Arc<Peer>>,
    }

    impl Bridge for Echo {
        fn identity(&self) -> BridgeIdentity {
            BridgeIdentity {
                id: "echo".into(),
                name: "Echo".into(),
                version: "0.0.1".into(),
            }
        }
        fn capabilities(&self) -> Value {
            json!({"snapshot": false})
        }
        fn features(&self) -> &'static [&'static str] {
            &["settings"]
        }
        fn handle(self: Arc<Self>, req: Request) -> BoxFut<'static, Reply> {
            Box::pin(async move {
                match req.method.as_str() {
                    "echo" => {
                        let peer = self.peer.get().cloned();
                        Reply::new(Ok(req.params.clone())).then(Box::pin(async move {
                            if let Some(peer) = peer {
                                peer.notify("$/after", json!({})).await;
                            }
                        }))
                    }
                    "features" => {
                        let peer = self.peer.get().cloned();
                        let f = peer.map(|p| p.has_feature("settings")).unwrap_or(false);
                        Reply::new(Ok(json!(f)))
                    }
                    m => Reply::new(Err(method_not_found(m))),
                }
            })
        }
        fn shutdown(&self) -> BoxFut<'_, ()> {
            self.shutdowns.fetch_add(1, Ordering::SeqCst);
            Box::pin(async {})
        }
    }

    struct Client {
        tx: DuplexStream,
        rx: BufReader<DuplexStream>,
        next: i64,
    }

    impl Client {
        async fn send(&mut self, v: Value) {
            write_frame(&mut self.tx, v.to_string().as_bytes())
                .await
                .unwrap();
        }
        async fn read(&mut self) -> Value {
            let f = read_frame(&mut self.rx).await.unwrap().unwrap();
            serde_json::from_slice(&f).unwrap()
        }
        async fn call(&mut self, method: &str, params: Value) -> Value {
            self.next += 1;
            let id = self.next;
            self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
                .await;
            loop {
                let v = self.read().await;
                if v["id"] == id {
                    return v;
                }
            }
        }
    }

    fn start() -> (Client, Arc<Echo>, tokio::task::JoinHandle<()>) {
        let (tx, bridge_in) = duplex(1 << 16);
        let (bridge_out, rx) = duplex(1 << 16);
        let echo = Arc::new(Echo::default());
        let b = echo.clone();
        let task = tokio::spawn(serve(bridge_in, bridge_out, move |peer| {
            let _ = b.peer.set(peer);
            b
        }));
        let client = Client {
            tx,
            rx: BufReader::new(rx),
            next: 0,
        };
        (client, echo, task)
    }

    #[tokio::test]
    async fn initialize_negotiates_version_and_features() {
        let (mut c, _, task) = start();
        let r = c
            .call(
                "initialize",
                json!({"protocolVersions": ["1.4", "1.1"], "features": ["x-unknown", "settings", "settings"]}),
            )
            .await;
        assert_eq!(
            r["result"]["protocolVersion"], "1.3",
            "the lower of the offer and ours"
        );
        assert_eq!(r["result"]["bridge"]["id"], "echo");
        assert_eq!(r["result"]["capabilities"]["snapshot"], false);
        assert_eq!(r["result"]["features"], json!(["settings"]));
        assert_eq!(c.call("features", Value::Null).await["result"], true);
        drop(c);
        task.await.unwrap();
    }

    #[tokio::test]
    async fn initialize_applies_the_log_level_the_core_asks_for() {
        use crate::log::{current_rank, set_level};
        let (mut c, _, task) = start();
        // An unknown name is ignored; a known one is applied.
        c.call(
            "initialize",
            json!({"protocolVersions": ["1.2"], "logLevel": "debug"}),
        )
        .await;
        let debug = current_rank();
        c.call(
            "initialize",
            json!({"protocolVersions": ["1.2"], "logLevel": "nonsense"}),
        )
        .await;
        assert_eq!(current_rank(), debug, "an unknown name changes nothing");
        // Only this test changes the level, and it leaves the most verbose one behind so no
        // other test in this binary loses a line.
        assert!(set_level("debug"));
        assert_eq!(current_rank(), debug);
        drop(c);
        task.await.unwrap();
    }

    #[tokio::test]
    async fn initialize_without_features_sends_none() {
        let (mut c, _, task) = start();
        let r = c
            .call("initialize", json!({"protocolVersions": ["1.2"]}))
            .await;
        assert_eq!(r["result"]["protocolVersion"], "1.2");
        assert!(r["result"].get("features").is_none());
        assert_eq!(c.call("features", Value::Null).await["result"], false);
        drop(c);
        task.await.unwrap();
    }

    #[tokio::test]
    async fn initialize_errors() {
        let (mut c, _, task) = start();
        let r = c
            .call("initialize", json!({"protocolVersions": ["2.0"]}))
            .await;
        assert_eq!(r["error"]["code"], INCOMPATIBLE);
        assert_eq!(
            r["error"]["data"]["supported"],
            json!(["1.3", "1.2", "1.1", "1.0"])
        );
        let r = c.call("initialize", json!({})).await;
        assert_eq!(r["error"]["code"], INVALID_PARAMS);
        drop(c);
        task.await.unwrap();
    }

    #[tokio::test]
    async fn loop_answers_ping_shutdown_unknown_and_follow_ups() {
        let (mut c, echo, task) = start();
        assert_eq!(c.call("$/ping", Value::Null).await["result"], json!({}));
        let r = c.call("echo", json!({"a": 1})).await;
        assert_eq!(r["result"]["a"], 1);
        assert_eq!(
            c.read().await["method"],
            "$/after",
            "follow-up after the reply"
        );
        let r = c.call("nope", Value::Null).await;
        assert_eq!(r["error"]["code"], METHOD_NOT_FOUND);
        c.send(json!({"bad": true})).await;
        assert!(
            c.read().await["id"].is_null(),
            "invalid message gets id null"
        );
        assert!(c.call("shutdown", Value::Null).await["result"].is_null());
        c.send(json!({"jsonrpc": "2.0", "method": "exit"})).await;
        task.await.unwrap();
        assert_eq!(
            echo.shutdowns.load(Ordering::SeqCst),
            2,
            "shutdown, then stop"
        );
    }

    #[tokio::test]
    async fn oversize_frame_ends_the_loop() {
        let (mut c, echo, task) = start();
        c.tx.write_all(format!("Content-Length: {}\r\n\r\n", 5 << 20).as_bytes())
            .await
            .unwrap();
        task.await.unwrap();
        assert_eq!(echo.shutdowns.load(Ordering::SeqCst), 1, "stop still runs");
    }

    #[test]
    fn supported_versions_count_down_to_minor_zero() {
        assert_eq!(supported_versions((1, 2)), ["1.2", "1.1", "1.0"]);
        assert_eq!(supported_versions((2, 0)), ["2.0"]);
    }
}
