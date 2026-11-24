//! Owner: T12. Conformance runner for any camdeck-bridge/1 bridge (bp §13).
//!
//! [`Ctx`] holds the run configuration and the compiled JSON Schema. Each check spawns
//! its own [`BridgeUnderTest`]: `<exe> --stdio --fake [bridge args] --fixture <json>`,
//! with framed stdin/stdout, stderr captured to a buffer and a private `dataDir`.

pub mod checks;

use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::process::{ExitStatus, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use camdeck_bridge::proto::{framing, methods as m};
use jsonschema::Validator;
use serde_json::{Map, Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

pub use checks::checks;

/// A boxed, sendable future, as returned by [`Check::run`].
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// The outcome of one check: `Ok(detail)` on a pass, `Err(reason)` on a failure.
pub type CheckResult = Result<String, String>;

/// One conformance check of bp §13.
pub struct Check {
    /// Check number, 1 to [`checks::CHECK_COUNT`].
    pub n: u8,
    /// Short name.
    pub name: &'static str,
    /// Runs the check against a fresh bridge process.
    pub run: fn(&Ctx) -> BoxFuture<'_, CheckResult>,
}

/// The result of one check, ready to print.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    /// Check number.
    pub n: u8,
    /// Check name.
    pub name: &'static str,
    /// Whether the check passed.
    pub pass: bool,
    /// What was observed.
    pub detail: String,
}

impl std::fmt::Display for Outcome {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let verdict = if self.pass { "PASS" } else { "FAIL" };
        write!(f, "{verdict} {} {}: {}", self.n, self.name, self.detail)
    }
}

/// How long a single check may run in total.
const CHECK_TIMEOUT: Duration = Duration::from_secs(60);
/// How long to wait for a response to a request.
pub const REPLY_TIMEOUT: Duration = Duration::from_secs(10);
/// How long to wait for stdout or stderr to reach EOF after the process ended. Harness
/// grace, not a spec limit, so a loaded machine does not fail a check.
const PIPE_CLOSE_TIMEOUT: Duration = Duration::from_secs(10);
/// How much of the bridge's stderr the runner keeps: the last 1 MiB (BR-10).
const STDERR_TAIL_BYTES: usize = 1024 * 1024;

/// Appends `chunk` to `buf` and drops the oldest bytes so `buf` holds at most the last
/// `cap` bytes.
fn push_tail(buf: &mut Vec<u8>, chunk: &[u8], cap: usize) {
    if chunk.len() >= cap {
        buf.clear();
        buf.extend_from_slice(&chunk[chunk.len() - cap..]);
        return;
    }
    buf.extend_from_slice(chunk);
    if buf.len() > cap {
        buf.drain(..buf.len() - cap);
    }
}

/// Runs the checks (or only check `only`) one after another.
pub async fn run(ctx: &Ctx, only: Option<u8>) -> Vec<Outcome> {
    let mut outcomes = Vec::new();
    for check in checks() {
        if only.is_some_and(|n| n != check.n) {
            continue;
        }
        let result = match tokio::time::timeout(CHECK_TIMEOUT, (check.run)(ctx)).await {
            Ok(r) => r,
            Err(_) => Err(format!("timed out after {}s", CHECK_TIMEOUT.as_secs())),
        };
        let (pass, detail) = match result {
            Ok(d) => (true, d),
            Err(d) => (false, d),
        };
        outcomes.push(Outcome {
            n: check.n,
            name: check.name,
            pass,
            detail,
        });
    }
    outcomes
}

/// Run configuration shared by all checks.
pub struct Ctx {
    /// The bridge executable.
    pub bridge: PathBuf,
    /// The account fixture passed to the bridge with `--fixture`.
    pub fixture: PathBuf,
    /// The parsed fixture; `fields` supplies the login values.
    pub fixture_json: Value,
    /// Extra arguments for the bridge, after `--stdio --fake`.
    pub bridge_args: Vec<String>,
    /// The compiled protocol schema.
    pub schema: Schema,
}

impl Ctx {
    /// Loads the fixture and compiles the schema.
    pub fn new(
        bridge: PathBuf,
        fixture: PathBuf,
        bridge_args: Vec<String>,
    ) -> Result<Self, String> {
        let text = std::fs::read_to_string(&fixture)
            .map_err(|e| format!("cannot read fixture {}: {e}", fixture.display()))?;
        let fixture_json: Value = serde_json::from_str(&text)
            .map_err(|e| format!("fixture {} is not JSON: {e}", fixture.display()))?;
        Ok(Self {
            bridge,
            fixture,
            fixture_json,
            bridge_args,
            schema: Schema::load()?,
        })
    }

    /// Spawns the bridge with the configured fixture.
    pub fn spawn(&self) -> Result<BridgeUnderTest, String> {
        self.spawn_with_fixture(&self.fixture)
    }

    /// Spawns the bridge with another fixture file.
    pub fn spawn_with_fixture(&self, fixture: &Path) -> Result<BridgeUnderTest, String> {
        BridgeUnderTest::spawn(&self.bridge, &self.bridge_args, fixture)
    }
}

const SCHEMA_TEXT: &str =
    include_str!("../../../camdeck-bridge/schema/camdeck-bridge-1.schema.json");

/// The camdeck-bridge/1 JSON Schema: the envelope plus params and results per method.
pub struct Schema {
    envelope: Validator,
    methods: HashMap<String, MethodSchema>,
}

struct MethodSchema {
    /// `bridge->core` or `core->bridge`.
    direction: String,
    params: Option<Validator>,
    result: Option<Validator>,
}

impl Schema {
    /// Compiles the embedded schema.
    pub fn load() -> Result<Self, String> {
        let root: Value =
            serde_json::from_str(SCHEMA_TEXT).map_err(|e| format!("schema is not JSON: {e}"))?;
        let envelope = jsonschema::validator_for(&root).map_err(|e| format!("schema: {e}"))?;
        let table = root
            .get("x-camdeck-methods")
            .and_then(Value::as_object)
            .ok_or("schema has no x-camdeck-methods")?;
        let mut methods = HashMap::new();
        for (name, spec) in table {
            let part = |key: &str| -> Result<Option<Validator>, String> {
                match spec.get(key) {
                    None | Some(Value::Bool(true)) => Ok(None),
                    Some(sub) => sub_validator(&root, sub)
                        .map(Some)
                        .map_err(|e| format!("schema for {name} {key}: {e}")),
                }
            };
            methods.insert(
                name.clone(),
                MethodSchema {
                    direction: spec["direction"].as_str().unwrap_or_default().to_owned(),
                    params: part("params")?,
                    result: part("result")?,
                },
            );
        }
        Ok(Self { envelope, methods })
    }

    /// Validates one logged message: envelope, direction, and params or result.
    pub fn validate(&self, msg: &Logged) -> Result<(), String> {
        let what = msg.describe();
        if let Some(e) = self.envelope.iter_errors(&msg.value).next() {
            return Err(format!(
                "{what}: not a valid envelope: {e} at {}",
                e.instance_path()
            ));
        }
        let Some(method) = msg.method.as_deref() else {
            return Ok(());
        };
        let Some(spec) = self.methods.get(method) else {
            // Our own probes for unknown methods (check 4) are not in the schema; the
            // bridge must not invent methods of its own.
            return if msg.outgoing {
                Ok(())
            } else {
                Err(format!("{what}: unknown method"))
            };
        };
        let (validator, part) = if msg.value.get("method").is_some() {
            let expected = if msg.outgoing {
                "core->bridge"
            } else {
                "bridge->core"
            };
            if spec.direction != expected {
                return Err(format!("{what}: method goes {} only", spec.direction));
            }
            (&spec.params, "params")
        } else if msg.value.get("result").is_some() {
            (&spec.result, "result")
        } else {
            return Ok(());
        };
        let Some(validator) = validator else {
            return Ok(());
        };
        let value = msg.value.get(part).unwrap_or(&Value::Null);
        match validator.iter_errors(value).next() {
            None => Ok(()),
            Some(e) => Err(format!(
                "{what}: invalid {part}: {e} at {}",
                e.instance_path()
            )),
        }
    }
}

/// A validator for one subschema (such as `{"$ref": "#/$defs/X"}`) of the root schema,
/// keeping `$defs` reachable.
fn sub_validator(root: &Value, sub: &Value) -> Result<Validator, String> {
    let mut doc = root.clone();
    let obj = doc.as_object_mut().ok_or("schema root is not an object")?;
    obj.remove("anyOf");
    let sub = sub.as_object().ok_or("subschema is not an object")?;
    for (k, v) in sub {
        obj.insert(k.clone(), v.clone());
    }
    jsonschema::validator_for(&doc).map_err(|e| e.to_string())
}

/// One message on the wire, as the runner saw it.
#[derive(Debug, Clone)]
pub struct Logged {
    /// Sent by the runner (true) or by the bridge (false).
    pub outgoing: bool,
    /// The message.
    pub value: Value,
    /// The method: its own for requests and notifications, the request's for responses.
    pub method: Option<String>,
}

impl Logged {
    fn describe(&self) -> String {
        let arrow = if self.outgoing { "->" } else { "<-" };
        let kind = if self.value.get("method").is_some() {
            if self.value.get("id").is_some() {
                "request"
            } else {
                "notification"
            }
        } else if self.value.get("error").is_some() {
            "error response"
        } else {
            "response"
        };
        let method = self.method.as_deref().unwrap_or("?");
        format!("{arrow} {kind} {method}")
    }
}

/// A directory under the temp dir, removed on drop.
pub struct TempDir(PathBuf);

impl TempDir {
    /// Creates a fresh, empty directory.
    pub fn new(tag: &str) -> Result<Self, String> {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        let name = format!(
            "camdeck-conformance-{tag}-{}-{}-{nanos}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&path)
            .map_err(|e| format!("cannot create {}: {e}", path.display()))?;
        Ok(Self(path))
    }

    /// The directory.
    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

type Frame = Result<Vec<u8>, String>;

/// A running bridge process with framed I/O.
pub struct BridgeUnderTest {
    child: Child,
    stdin: Option<ChildStdin>,
    frames: mpsc::UnboundedReceiver<Frame>,
    stderr: Arc<Mutex<Vec<u8>>>,
    stderr_task: Option<JoinHandle<()>>,
    data_dir: TempDir,
    next_id: i64,
    /// Requests sent, by id, to name the method of each response.
    pending: HashMap<String, String>,
    /// Messages from the bridge read while waiting for something else.
    inbox: VecDeque<Value>,
    /// Every message sent and received, in order.
    pub log: Vec<Logged>,
}

impl BridgeUnderTest {
    fn spawn(exe: &Path, extra: &[String], fixture: &Path) -> Result<Self, String> {
        let data_dir = TempDir::new("data")?;
        let mut child = Command::new(exe)
            .arg("--stdio")
            .arg("--fake")
            .args(extra)
            .arg("--fixture")
            .arg(fixture)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| format!("cannot start {}: {e}", exe.display()))?;
        let stdin = child.stdin.take();
        let stdout = child.stdout.take().ok_or("no stdout pipe")?;
        let mut stderr_pipe = child.stderr.take().ok_or("no stderr pipe")?;

        // Unbounded on purpose (BR-10): with a bounded channel the reader task would stall
        // once checks stop reading (e.g. in `wait_exit`), the bridge would block on a full
        // stdout pipe and could not exit. Memory is limited by CHECK_TIMEOUT instead.
        let (tx, frames) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            let mut reader = BufReader::new(stdout);
            loop {
                match framing::read_frame(&mut reader).await {
                    Ok(Some(body)) => {
                        if tx.send(Ok(body)).is_err() {
                            break;
                        }
                    }
                    Ok(None) => break,
                    Err(e) => {
                        let _ = tx.send(Err(format!("bad framing on stdout: {e}")));
                        break;
                    }
                }
            }
        });

        let stderr = Arc::new(Mutex::new(Vec::new()));
        let sink = stderr.clone();
        let stderr_task = tokio::spawn(async move {
            let mut buf = [0u8; 8192];
            while let Ok(n) = stderr_pipe.read(&mut buf).await {
                if n == 0 {
                    break;
                }
                push_tail(
                    &mut sink.lock().unwrap_or_else(PoisonError::into_inner),
                    &buf[..n],
                    STDERR_TAIL_BYTES,
                );
            }
        });

        Ok(Self {
            child,
            stdin,
            frames,
            stderr,
            stderr_task: Some(stderr_task),
            data_dir,
            next_id: 1,
            pending: HashMap::new(),
            inbox: VecDeque::new(),
            log: Vec::new(),
        })
    }

    /// The bridge's `dataDir`.
    pub fn data_dir(&self) -> &Path {
        self.data_dir.path()
    }

    /// Writes one frame with `body`, unlogged.
    pub async fn send_raw(&mut self, body: &[u8]) -> Result<(), String> {
        let stdin = self.stdin.as_mut().ok_or("stdin already closed")?;
        framing::write_frame(stdin, body)
            .await
            .map_err(|e| format!("cannot write to the bridge: {e}"))
    }

    /// Writes `bytes` to stdin as they are, with no framing (check 13).
    pub async fn send_bytes(&mut self, bytes: &[u8]) -> Result<(), String> {
        let stdin = self.stdin.as_mut().ok_or("stdin already closed")?;
        stdin
            .write_all(bytes)
            .await
            .map_err(|e| format!("cannot write to the bridge: {e}"))?;
        stdin
            .flush()
            .await
            .map_err(|e| format!("cannot write to the bridge: {e}"))
    }

    /// Sends one message and logs it.
    pub async fn send(&mut self, value: Value) -> Result<(), String> {
        let method = value
            .get("method")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let body = serde_json::to_vec(&value).map_err(|e| e.to_string())?;
        self.log.push(Logged {
            outgoing: true,
            value,
            method,
        });
        self.send_raw(&body).await
    }

    /// Sends a notification.
    pub async fn notify(&mut self, method: &str, params: Value) -> Result<(), String> {
        self.send(json!({"jsonrpc": "2.0", "method": method, "params": params}))
            .await
    }

    /// Reads the next message from stdout; EOF, a framing error, non-JSON and a timeout
    /// are errors.
    pub async fn read(&mut self, timeout: Duration) -> Result<Value, String> {
        let frame = match tokio::time::timeout(timeout, self.frames.recv()).await {
            Err(_) => return Err(format!("no message within {} ms", timeout.as_millis())),
            Ok(None) => return Err("the bridge closed stdout".into()),
            Ok(Some(frame)) => frame?,
        };
        let value: Value = serde_json::from_slice(&frame)
            .map_err(|e| format!("a frame on stdout is not JSON: {e}"))?;
        if !value.is_object() {
            return Err("a frame on stdout is not a JSON object".into());
        }
        let method = match value.get("method").and_then(Value::as_str) {
            Some(method) => Some(method.to_owned()),
            None => value
                .get("id")
                .and_then(|id| self.pending.get(&id.to_string()).cloned()),
        };
        self.log.push(Logged {
            outgoing: false,
            value: value.clone(),
            method,
        });
        Ok(value)
    }

    /// Sends a request and waits for its response: `Ok(Ok(result))`, `Ok(Err(error))`.
    /// Other messages that arrive meanwhile go to the inbox.
    pub async fn request(
        &mut self,
        method: &str,
        params: Value,
    ) -> Result<Result<Value, Value>, String> {
        let id = json!(self.next_id);
        self.next_id += 1;
        self.pending.insert(id.to_string(), method.to_owned());
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
            .await?;
        let deadline = Instant::now() + REPLY_TIMEOUT;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let msg = self
                .read(left)
                .await
                .map_err(|e| format!("waiting for the {method} response: {e}"))?;
            if msg.get("method").is_none() && msg.get("id") == Some(&id) {
                return Ok(match msg.get("error") {
                    Some(error) => Err(error.clone()),
                    None => Ok(msg.get("result").cloned().unwrap_or(Value::Null)),
                });
            }
            self.inbox.push_back(msg);
        }
    }

    /// Sends a request that must succeed and returns its result.
    pub async fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.request(method, params)
            .await?
            .map_err(|e| format!("{method} failed: {}", error_summary(&e)))
    }

    /// Sends a request that must fail with `code` and returns the error object.
    pub async fn call_err(
        &mut self,
        method: &str,
        params: Value,
        code: i64,
    ) -> Result<Value, String> {
        match self.request(method, params).await? {
            Ok(result) => Err(format!(
                "{method} succeeded with {result}, expected error {code}"
            )),
            Err(e) if e.get("code").and_then(Value::as_i64) == Some(code) => Ok(e),
            Err(e) => Err(format!(
                "{method} gave error {}, expected {code}",
                error_summary(&e)
            )),
        }
    }

    /// Waits for a message from the bridge that `want` accepts, looking at the inbox first.
    pub async fn wait_for(
        &mut self,
        timeout: Duration,
        want: impl Fn(&Value) -> bool,
    ) -> Result<Value, String> {
        if let Some(i) = self.inbox.iter().position(&want) {
            return Ok(self.inbox.remove(i).unwrap_or_default());
        }
        let deadline = Instant::now() + timeout;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let msg = self.read(left).await?;
            if want(&msg) {
                return Ok(msg);
            }
            self.inbox.push_back(msg);
        }
    }

    /// `initialize` with version 1.0 and this bridge's `dataDir`, then `initialized`.
    /// Returns the `initialize` result.
    pub async fn initialize(&mut self) -> Result<Value, String> {
        let params = initialize_params(&["1.0"], self.data_dir());
        let result = self.call(m::INITIALIZE, params).await?;
        self.notify(m::INITIALIZED, json!({})).await?;
        Ok(result)
    }

    /// Closes the bridge's stdin.
    pub fn close_stdin(&mut self) {
        self.stdin = None;
    }

    /// Waits for the process to exit; kills it and fails after `timeout`.
    pub async fn wait_exit(&mut self, timeout: Duration) -> Result<ExitStatus, String> {
        match tokio::time::timeout(timeout, self.child.wait()).await {
            Ok(status) => status.map_err(|e| format!("cannot wait for the bridge: {e}")),
            Err(_) => {
                let _ = self.child.start_kill();
                Err(format!("still running after {} ms", timeout.as_millis()))
            }
        }
    }

    /// Reads the rest of stdout after the process ended; fails on a framing error.
    pub async fn drain(&mut self) -> Result<(), String> {
        loop {
            match tokio::time::timeout(PIPE_CLOSE_TIMEOUT, self.frames.recv()).await {
                Err(_) => {
                    return Err(format!(
                        "stdout still open {} s after exit",
                        PIPE_CLOSE_TIMEOUT.as_secs()
                    ));
                }
                Ok(None) => return Ok(()),
                Ok(Some(Err(e))) => return Err(e),
                Ok(Some(Ok(frame))) => {
                    let value: Value = serde_json::from_slice(&frame)
                        .map_err(|e| format!("a frame on stdout is not JSON: {e}"))?;
                    self.log.push(Logged {
                        outgoing: false,
                        value,
                        method: None,
                    });
                }
            }
        }
    }

    /// Everything the bridge wrote to stderr; after exit, waits for the pipe to close.
    pub async fn stderr(&mut self) -> Vec<u8> {
        if let Some(task) = self.stderr_task.take()
            && self.child.try_wait().ok().flatten().is_some()
        {
            let _ = tokio::time::timeout(PIPE_CLOSE_TIMEOUT, task).await;
        }
        self.stderr
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Messages received from the bridge.
    pub fn received(&self) -> impl Iterator<Item = &Value> {
        self.log.iter().filter(|l| !l.outgoing).map(|l| &l.value)
    }
}

impl Drop for BridgeUnderTest {
    fn drop(&mut self) {
        let _ = self.child.start_kill();
    }
}

/// `initialize` params offering `versions`.
pub fn initialize_params(versions: &[&str], data_dir: &Path) -> Value {
    json!({
        "protocolVersions": versions,
        "core": {"name": "camdeck-bridge-conformance", "version": env!("CARGO_PKG_VERSION")},
        "locale": "en-US",
        "dataDir": data_dir,
        "logLevel": "debug"
    })
}

/// `code message` of a JSON-RPC error object, for failure details.
pub fn error_summary(error: &Value) -> String {
    let code = error
        .get("code")
        .map_or_else(|| "?".into(), Value::to_string);
    let message = error.get("message").and_then(Value::as_str).unwrap_or("");
    format!("{code} {message:?}")
}

/// Login values for the fields of a `user_input` step: plain strings, and
/// `{"secret": ...}` for fields of kind `secret` or `captcha`.
pub fn login_values(step: &Value, fixture_fields: &Value) -> Result<Map<String, Value>, String> {
    let fields = step
        .get("fields")
        .and_then(Value::as_array)
        .ok_or("user_input step has no fields")?;
    let mut values = Map::new();
    for field in fields {
        let name = field
            .get("name")
            .and_then(Value::as_str)
            .ok_or("login field without a name")?;
        let value = fixture_fields
            .get(name)
            .and_then(Value::as_str)
            .ok_or_else(|| format!("the fixture has no value for login field {name:?}"))?;
        let kind = field.get("kind").and_then(Value::as_str);
        let value = if matches!(kind, Some("secret" | "captcha")) {
            json!({"secret": value})
        } else {
            json!(value)
        };
        values.insert(name.to_owned(), value);
    }
    Ok(values)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn push_tail_keeps_last_cap_bytes() {
        let mut buf = Vec::new();
        push_tail(&mut buf, b"hello ", 10);
        assert_eq!(buf, b"hello ");
        push_tail(&mut buf, b"world", 10);
        assert_eq!(buf, b"ello world");

        // Single chunk larger than cap replaces everything with its tail.
        push_tail(&mut buf, b"0123456789abcdef", 5);
        assert_eq!(buf, b"bcdef");

        // Exact cap chunk replaces everything.
        push_tail(&mut buf, b"12345", 5);
        assert_eq!(buf, b"12345");
    }
}
