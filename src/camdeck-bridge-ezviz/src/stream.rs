//! Remote live video and SD-card playback: sessions, the media helper and its supervision.
//!
//! The media path is the separate i686 helper `ezviz-cas.exe` (or, in `--fake` mode and the
//! tests, this executable with `--fake-helper`, see [`crate::fake_helper`]). For each stream
//! the bridge spawns one helper process and supervises it:
//!
//! - The helper gets exactly one JSON line on stdin (the cloud session, the camera serial, the
//!   stream, the pipe name) and then stdin is closed. No secret ever goes on argv or in the
//!   environment, and the request buffer is wiped after the write.
//! - The helper is a named-pipe client. The core created the pipe server and gave its name in
//!   `stream.open` (`pipeName`); the helper writes bridge-protocol section 7.3 records to it.
//! - When the helper exits the supervisor respawns it (a live stream on any exit, a playback on
//!   a non-zero exit) after 0.5 s, 1 s and 2 s. The fourth exit within 60 s ends the session:
//!   `stream.ended {sessionId, reason, message}` and the session is dropped. Two helpers in a
//!   row that each die within 5 s of spawn with the same stderr reason end it at once: more
//!   respawns would fail the same way, and the core can show why sooner (ADR-0021). Every respawn
//!   re-reads the cloud session, so a refreshed token is used. A respawned playback resumes
//!   from the last delivered timestamp minus a small overlap (2 s) instead of starting again
//!   from the beginning.
//! - A playback helper that exits 0 has delivered its whole range: `stream.ended` with reason
//!   `expired` (the section 7.2 reason closest to "ran to its end").
//! - `stream.close` kills the helper, waits for it and stops the supervisor, so no process is
//!   left behind. [`StreamManager::stop_all`] does that for every session (shutdown, EOF).
//!
//! `stream.ended` reasons: `offline` or `kicked` when the helper's stderr text says so (or the
//! account is offline), else `error`. Of the helper's stderr only the most useful line is kept
//! (see [`pick_reason`]): the last `error:` line, else the last line that is not a known
//! diagnostic such as `[ezviz-cas] integrity`. It is scrubbed of the session secrets and cut to
//! 160 characters before it is logged or sent.
//!
//! Seek is a new `playback.open` with a new range; the core closes the old session.

use std::collections::{HashMap, VecDeque};
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};

use camdeck_bridge::proto::codes::{INTERNAL, NOT_SUPPORTED, TIMEOUT, VENDOR};
use camdeck_bridge::proto::message::RpcError;
use camdeck_bridge::proto::methods::{
    self as m, KeepaliveResult, SecretValue, SessionParams, StreamEnded, StreamKind,
    StreamOpenParams, StreamOpenResult, WireCodec,
};
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStderr, Command};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

use crate::api::{ApiError, Session};
use crate::errors::rpc_err;
use crate::ids::serial_of;
use crate::log::log;
use crate::session::{Accounts, Notify};
use camdeck_bridge_sdk::{invalid_params, lock, not_supported, parse, to_json};

/// Every pipe name the core hands out starts with this.
const PIPE_PREFIX: &str = r"\\.\pipe\camdeck-";
/// Longest accepted pipe name.
const MAX_PIPE_NAME: usize = 200;
/// `stream.open` and `playback.open` return within this, or fail with a timeout.
const OPEN_TIMEOUT: Duration = Duration::from_secs(15);
/// A `search` helper run may take this long.
const SEARCH_TIMEOUT: Duration = Duration::from_secs(60);
/// Longest wait for the cloud recording list.
const CLOUD_LIST_TIMEOUT: Duration = Duration::from_secs(20);
/// Longest range `playback.list` and `playback.open` accept.
const MAX_RANGE_SECS: i64 = 7 * 24 * 3600;
/// Delays before the first, second and third respawn.
const BACKOFF: [Duration; 3] = [
    Duration::from_millis(500),
    Duration::from_secs(1),
    Duration::from_secs(2),
];
/// Helper exits older than this no longer count towards giving up.
const FAIL_WINDOW: Duration = Duration::from_secs(60);
/// A helper that exits sooner than this after its spawn never got going.
const QUICK_EXIT: Duration = Duration::from_secs(5);
/// Longest helper stderr line kept, in characters.
const MAX_REASON_CHARS: usize = 160;
/// Longest helper stderr line read, in bytes; the rest of a longer line is dropped.
const STDERR_READ: u64 = 512;
/// Overlap in seconds subtracted when resuming a respawned playback helper.
const PLAYBACK_RESPAWN_OVERLAP_SECS: i64 = 2;
/// Largest `search` answer accepted.
const MAX_SEARCH_OUT: usize = 4 * 1024 * 1024;
/// `CREATE_NO_WINDOW`: no console window for the helper.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// How to start the media helper: a program and the arguments that come before the helper's own
/// (`live`, `playback ...`, `search ...`).
#[derive(Debug, Clone)]
pub struct HelperCmd {
    program: PathBuf,
    prefix: Vec<OsString>,
}

impl HelperCmd {
    /// The real helper, `ezviz-cas.exe`.
    pub fn real(program: impl Into<PathBuf>) -> Self {
        HelperCmd {
            program: program.into(),
            prefix: Vec::new(),
        }
    }

    /// The fake helper: this bridge executable with the hidden first argument `--fake-helper`.
    pub fn fake(bridge_exe: impl Into<PathBuf>) -> Self {
        HelperCmd {
            program: bridge_exe.into(),
            prefix: vec![OsString::from("--fake-helper")],
        }
    }
}

/// What a helper run does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Job {
    Live,
    Playback { begin: i64, end: i64 },
    Search { begin: i64, end: i64 },
}

impl Job {
    fn args(self) -> Vec<String> {
        let range = |cmd: &str, b: i64, e: i64| {
            vec![
                cmd.to_string(),
                "--begin".to_string(),
                b.to_string(),
                "--end".to_string(),
                e.to_string(),
            ]
        };
        match self {
            Job::Live => vec!["live".to_string()],
            Job::Playback { begin, end } => range("playback", begin, end),
            Job::Search { begin, end } => range("search", begin, end),
        }
    }

    fn is_search(self) -> bool {
        matches!(self, Job::Search { .. })
    }
}

/// One helper run's parameters, except the cloud session.
#[derive(Debug, Clone)]
struct Spec {
    serial: String,
    /// 1 main, 2 sub.
    stream: u8,
    pipe: Option<String>,
    /// Optional per-camera verification code / encryption key.
    key: Option<SecretString>,
    job: Job,
}

/// The helper's stdin request (one JSON line).
#[derive(Serialize)]
struct HelperRequest<'a> {
    api_host: &'a str,
    session_id: &'a str,
    #[serde(skip_serializing_if = "str_is_empty")]
    rf_session_id: &'a str,
    feature_code: &'a str,
    serial: &'a str,
    channel: u32,
    stream: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    key: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pipe: Option<&'a str>,
}

fn str_is_empty(s: &&str) -> bool {
    s.is_empty()
}

/// The request line for the helper. The secrets are exposed only while this serialises; the
/// caller wipes the buffer after the write.
fn request_bytes(session: &Session, spec: &Spec) -> Vec<u8> {
    let req = HelperRequest {
        api_host: &session.api_domain,
        session_id: session.session_id.expose_secret(),
        rf_session_id: session.refresh_session_id.expose_secret(),
        feature_code: &session.feature_code,
        serial: &spec.serial,
        channel: 1,
        stream: spec.stream,
        key: spec.key.as_ref().map(|k| k.expose_secret()),
        pipe: spec.pipe.as_deref(),
    };
    let mut buf = serde_json::to_vec(&req).unwrap_or_default();
    buf.push(b'\n');
    buf
}

/// The answer to `stream.open` and `playback.*` when this bridge has no media helper (the
/// helper only runs on Windows, so mobile hosts the bridge without one).
const NO_HELPER: &str = "live video and playback are not available on this platform";

fn helper_error(what: &str) -> RpcError {
    RpcError::new(INTERNAL, what.to_string())
}

/// Starts the helper and feeds it the request. The child's stderr is left piped; stdout is
/// piped for `search` only.
async fn spawn_child(
    helper: &HelperCmd,
    session: &Session,
    spec: &Spec,
) -> Result<Child, RpcError> {
    let mut cmd = Command::new(&helper.program);
    cmd.args(&helper.prefix)
        .args(spec.job.args())
        .kill_on_drop(true)
        .stdin(Stdio::piped())
        .stdout(
            if spec.job.is_search() || matches!(spec.job, Job::Playback { .. }) {
                Stdio::piped()
            } else {
                Stdio::null()
            },
        )
        .stderr(Stdio::piped());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let mut child = cmd.spawn().map_err(|e| {
        log(
            "error",
            "media helper did not start",
            json!({"kind": format!("{:?}", e.kind())}),
        );
        helper_error("cannot start the media helper")
    })?;
    if let Some(mut stdin) = child.stdin.take() {
        let mut buf = request_bytes(session, spec);
        // A write error means the helper is already gone; the supervisor sees the exit.
        let _ = tokio::time::timeout(Duration::from_secs(5), stdin.write_all(&buf)).await;
        buf.fill(0);
        drop(stdin);
    }
    Ok(child)
}

/// The session secrets and optional camera encryption key, kept only to scrub helper output.
fn secrets_of(session: &Session, key: Option<&SecretString>) -> Vec<SecretString> {
    let mut out = vec![
        session.session_id.clone(),
        session.refresh_session_id.clone(),
        session.feature_code.clone().into(),
    ];
    if let Some(k) = key {
        out.push(k.clone());
    }
    out
}

/// A helper line made safe to log and send: secrets replaced, control characters dropped,
/// cut to [`MAX_REASON_CHARS`].
fn scrub(raw: &[u8], secrets: &[SecretString]) -> String {
    let mut s = String::from_utf8_lossy(raw).into_owned();
    for secret in secrets {
        let secret = secret.expose_secret();
        if !secret.is_empty() {
            s = s.replace(secret, "***");
        }
    }
    let kept: String = s
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_REASON_CHARS)
        .collect();
    kept.trim().to_string()
}

/// `auth`, `offline` or `kicked` when the helper's text says so, else `error`.
fn reason_for(text: &str) -> &'static str {
    let t = text.to_ascii_lowercase();
    if t.contains("encryption key") || t.contains("encrypt key") || t.contains("verification code")
    {
        "auth"
    } else if t.contains("offline") {
        "offline"
    } else if t.contains("kick") {
        "kicked"
    } else {
        "error"
    }
}

/// A running helper and the tasks reading its stderr and stdout streams.
struct Spawned {
    child: Child,
    stderr: Option<JoinHandle<String>>,
    stdout: Option<JoinHandle<()>>,
    last_ts: Arc<AtomicI64>,
    started: Instant,
}

impl Spawned {
    fn new(mut child: Child, secrets: Vec<SecretString>, is_playback: bool) -> Self {
        let stderr = child
            .stderr
            .take()
            .map(|e| tokio::spawn(read_reason(e, secrets)));
        let last_ts = Arc::new(AtomicI64::new(-1));
        let stdout = if is_playback {
            child.stdout.take().map(|out| {
                let ts = last_ts.clone();
                tokio::spawn(async move {
                    let mut reader = BufReader::new(out).lines();
                    while let Ok(Some(line)) = reader.next_line().await {
                        if let Some(val) = parse_progress(&line) {
                            ts.store(val, Ordering::Relaxed);
                        }
                    }
                })
            })
        } else {
            None
        };
        Spawned {
            child,
            stderr,
            stdout,
            last_ts,
            started: Instant::now(),
        }
    }

    /// The scrubbed stderr text and wait for stdout drain, once the process has exited.
    async fn finish_streams(&mut self) -> String {
        let text = match self.stderr.take() {
            Some(task) => tokio::time::timeout(Duration::from_secs(1), task)
                .await
                .ok()
                .and_then(Result::ok)
                .unwrap_or_default(),
            None => String::new(),
        };
        if let Some(task) = self.stdout.take() {
            let _ = tokio::time::timeout(Duration::from_secs(1), task).await;
        }
        text
    }
}

fn parse_progress(line: &str) -> Option<i64> {
    let s = line.strip_prefix("progress ").unwrap_or(line).trim();
    s.parse::<i64>().ok()
}

/// Whether a helper stderr line is a known diagnostic, never the reason it failed.
fn is_diagnostic(line: &str) -> bool {
    let l = line.trim();
    l.is_empty() || l.starts_with("[ezviz-cas]") || l.starts_with("progress ")
}

/// The stage names the helper times (`[ezviz-cas] stage <name> <ms>ms`); the same list as
/// `STAGES` in `helpers/ezviz-cas/src/bridge.rs`. A line with any other name is ignored.
const HELPER_STAGES: [&str; 7] = [
    "cloud",
    "pagelist",
    "vtm_info",
    "token",
    "encrypt_key",
    "vtm_start",
    "first_packet",
];

/// The stage name and milliseconds of a helper stage timing line; `None` for any other line,
/// an unknown name or extra text, so nothing but a fixed name and a number is ever logged.
fn stage_of(line: &str) -> Option<(&'static str, u64)> {
    let rest = line.trim().strip_prefix("[ezviz-cas] stage ")?;
    let (name, ms) = rest.split_once(' ')?;
    let ms = ms.strip_suffix("ms")?;
    if ms.is_empty() || !ms.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let name = HELPER_STAGES.iter().find(|s| **s == name)?;
    Some((name, ms.parse().ok()?))
}

/// Logs how long one step of opening a stream took, at debug level and with no ids.
fn log_stage(stage: &str, ms: u64) {
    log(
        "debug",
        "stream open stage",
        json!({"stage": stage, "ms": ms}),
    );
}

fn log_since(stage: &str, since: Instant) {
    log_stage(stage, since.elapsed().as_millis() as u64);
}

/// VTM answers the helper has already retried (it ends with `(<code>)`, see
/// `stream_info_reason` in the helper): a respawn would only get the same answer.
const FINAL_VTM_CODES: [&str; 12] = [
    "5400", "5403", "5404", "5405", "5406", "5407", "5409", "5411", "5416", "5503", "5504", "5546",
];

/// Whether the helper's message is a final VTM answer (see [`FINAL_VTM_CODES`]).
fn is_final_vtm_answer(message: &str) -> bool {
    message.starts_with("vtm: ")
        && FINAL_VTM_CODES
            .iter()
            .any(|c| message.trim_end().ends_with(&format!("({c})")))
}

/// Keeps the more useful of two helper stderr lines as they arrive: an `error:` line beats any
/// other line and a later line beats an earlier one of the same kind; a diagnostic never
/// replaces a real line. Returns the line with any `error:` prefix removed.
fn pick_reason(best: &mut Option<(bool, String)>, line: &str) {
    let line = line.trim();
    if is_diagnostic(line) {
        if best.is_none() && !line.is_empty() {
            // Only a diagnostic so far: better than nothing, but weaker than any real line.
            *best = Some((false, String::new()));
        }
        return;
    }
    let (is_error, text) = match line.strip_prefix("error:") {
        Some(rest) => (true, rest.trim().to_string()),
        None => (false, line.to_string()),
    };
    if best
        .as_ref()
        .is_none_or(|(had_error, _)| is_error || !had_error)
    {
        *best = Some((is_error, text));
    }
}

/// The most useful line of a whole helper stderr text, scrubbed (see [`pick_reason`]).
fn reason_of(stderr: &[u8], secrets: &[SecretString]) -> String {
    let mut best = None;
    for line in stderr.split(|b| *b == b'\n') {
        pick_reason(&mut best, &scrub_line(line, secrets));
    }
    best.map(|(_, t)| t).unwrap_or_default()
}

/// One line scrubbed of secrets before it is looked at; the length cap applies to the result.
fn scrub_line(raw: &[u8], secrets: &[SecretString]) -> String {
    let mut s = String::from_utf8_lossy(raw).into_owned();
    for secret in secrets {
        let secret = secret.expose_secret();
        if !secret.is_empty() {
            s = s.replace(secret, "***");
        }
    }
    s
}

/// Reads helper stderr until it closes, each line bounded to [`STDERR_READ`] bytes, and returns
/// the most useful line scrubbed (see [`pick_reason`]).
async fn read_reason(stderr: ChildStderr, secrets: Vec<SecretString>) -> String {
    let mut r = BufReader::new(stderr);
    let mut best = None;
    let mut line = Vec::new();
    loop {
        line.clear();
        match (&mut r)
            .take(STDERR_READ)
            .read_until(b'\n', &mut line)
            .await
        {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        if line.last() != Some(&b'\n') && line.len() as u64 == STDERR_READ {
            // Over-long line: drop the rest of it.
            let mut rest = Vec::new();
            let _ = r.read_until(b'\n', &mut rest).await;
        }
        let line = scrub_line(&line, &secrets);
        if let Some((stage, ms)) = stage_of(&line) {
            log_stage(stage, ms);
        }
        pick_reason(&mut best, &line);
    }
    let text = best.map(|(_, t)| t).unwrap_or_default();
    scrub(text.as_bytes(), &secrets)
}

async fn read_search_output<R: tokio::io::AsyncRead + Unpin>(
    reader: R,
) -> std::io::Result<Vec<u8>> {
    let mut output = Vec::new();
    reader
        .take((MAX_SEARCH_OUT + 1) as u64)
        .read_to_end(&mut output)
        .await?;
    Ok(output)
}

/// Checks a pipe name the core sent: `\\.\pipe\camdeck-` and then letters, digits, `_` or `-`
/// only (no path separators), at most [`MAX_PIPE_NAME`] characters.
fn validate_pipe(name: Option<&str>) -> Result<String, RpcError> {
    let bad = || invalid_params("pipeName must be \\\\.\\pipe\\camdeck-<id>");
    let name = name.ok_or_else(bad)?;
    let rest = name.strip_prefix(PIPE_PREFIX).ok_or_else(bad)?;
    let ok = !rest.is_empty()
        && name.len() <= MAX_PIPE_NAME
        && rest
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    if ok { Ok(name.to_string()) } else { Err(bad()) }
}

/// `main` is helper stream 1, `sub` is 2.
fn stream_number(name: &str) -> Result<u8, RpcError> {
    match name {
        "main" => Ok(1),
        "sub" => Ok(2),
        _ => Err(invalid_params("stream must be main or sub")),
    }
}

/// A playback range from two RFC 3339 times, as unix seconds: `from >= 0`, `to > from`, at
/// most seven days.
fn parse_range(from: &str, to: &str) -> Result<(i64, i64), RpcError> {
    let t = |s: &str, what: &str| {
        OffsetDateTime::parse(s, &Rfc3339)
            .map(|t| t.unix_timestamp())
            .map_err(|_| invalid_params(format!("{what} must be an RFC 3339 time")))
    };
    let (b, e) = (t(from, "from")?, t(to, "to")?);
    if b < 0 || e <= b {
        return Err(invalid_params("range must have 0 <= from < to"));
    }
    if e - b > MAX_RANGE_SECS {
        return Err(invalid_params("range is longer than 7 days"));
    }
    Ok((b, e))
}

/// Where recordings come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Source {
    Sd,
    Cloud,
}

/// `sd` or `cloud`; anything else is a bad value.
fn check_source(source: &str) -> Result<Source, RpcError> {
    match source {
        "sd" => Ok(Source::Sd),
        "cloud" => Ok(Source::Cloud),
        _ => Err(invalid_params("source must be sd or cloud")),
    }
}

fn rfc3339(unix: i64) -> String {
    OffsetDateTime::from_unix_timestamp(unix)
        .ok()
        .and_then(|t| t.format(&Rfc3339).ok())
        .unwrap_or_default()
}

/// The recordings clipped to `[begin, end]`, empty ones dropped, sorted, overlapping or touching
/// ones merged.
fn clip_segments(records: &[[i64; 2]], begin: i64, end: i64) -> Vec<(i64, i64)> {
    let mut v: Vec<(i64, i64)> = records
        .iter()
        .map(|r| (r[0].max(begin), r[1].min(end)))
        .filter(|(s, e)| s < e)
        .collect();
    v.sort_unstable();
    let mut out: Vec<(i64, i64)> = Vec::with_capacity(v.len());
    for (s, e) in v {
        match out.last_mut() {
            Some(last) if s <= last.1 => last.1 = last.1.max(e),
            _ => out.push((s, e)),
        }
    }
    out
}

/// Records a helper exit at `now` and says how long to wait before the respawn, or `None` when
/// the session has failed too often and must end.
fn failure_delay(exits: &mut VecDeque<Instant>, now: Instant) -> Option<Duration> {
    exits.push_back(now);
    while exits
        .front()
        .is_some_and(|t| now.duration_since(*t) > FAIL_WINDOW)
    {
        exits.pop_front();
    }
    BACKOFF.get(exits.len() - 1).copied()
}

/// Records a helper exit after `ran` with `message`; `true` when it is the second quick exit
/// in a row with the same message, so respawning again would only fail the same way.
fn repeats_quick_failure(prev: &mut Option<String>, ran: Duration, message: &str) -> bool {
    if ran >= QUICK_EXIT {
        *prev = None;
        return false;
    }
    let same = prev.as_deref() == Some(message);
    *prev = Some(message.to_owned());
    same
}

/// A session the manager keeps.
struct Running {
    stop: oneshot::Sender<()>,
    task: JoinHandle<()>,
}

impl Running {
    /// Stops the supervisor (which kills and reaps the helper) and waits for it.
    async fn shutdown(self) {
        let _ = self.stop.send(());
        let mut task = self.task;
        if tokio::time::timeout(Duration::from_secs(5), &mut task)
            .await
            .is_err()
        {
            task.abort();
            let _ = task.await;
        }
    }
}

type Live = Arc<StdMutex<HashMap<String, Running>>>;

/// Everything a supervisor task needs.
struct Sup {
    accounts: Arc<Accounts>,
    notify: Arc<dyn Notify>,
    helper: HelperCmd,
    live: Live,
}

enum Watched {
    Stopped,
    Finished,
    Failed {
        reason: &'static str,
        message: String,
        /// How long the helper ran.
        ran: Duration,
    },
}

impl Sup {
    /// Waits for the helper to exit or for `stop`.
    async fn watch(
        mut run: Spawned,
        id: &str,
        job: Job,
        stop: &mut oneshot::Receiver<()>,
    ) -> (Watched, Option<i64>) {
        let status = tokio::select! {
            _ = &mut *stop => {
                let _ = run.child.kill().await;
                return (Watched::Stopped, None);
            }
            s = run.child.wait() => s,
        };
        let ran = run.started.elapsed();
        let text = run.finish_streams().await;
        let last_ts = run.last_ts.load(Ordering::Relaxed);
        let last_ts = (last_ts >= 0).then_some(last_ts);
        let code = status.ok().and_then(|s| s.code());
        log(
            "info",
            "media helper exited",
            json!({"session": id, "code": code, "reason": text, "last_ts": last_ts}),
        );
        if matches!(job, Job::Playback { .. }) && code == Some(0) {
            return (Watched::Finished, last_ts);
        }
        let message = if text.is_empty() {
            match code {
                Some(c) => format!("media helper exited with code {c}"),
                None => "media helper stopped".to_string(),
            }
        } else {
            text
        };
        (
            Watched::Failed {
                reason: reason_for(&message),
                message,
                ran,
            },
            last_ts,
        )
    }

    /// A fresh cloud session and a new helper process.
    async fn respawn(&self, spec: &Spec) -> Result<Spawned, (&'static str, String)> {
        let t = Instant::now();
        let session = self.accounts.session_for(&spec.serial).await.map_err(|e| {
            let reason = match e {
                ApiError::Offline(_) | ApiError::DeviceOffline => "offline",
                _ => "error",
            };
            (reason, rpc_err(&e).message)
        })?;
        log_since("session", t);
        let secrets = secrets_of(&session, spec.key.as_ref());
        let is_playback = matches!(spec.job, Job::Playback { .. });
        let t = Instant::now();
        let child = spawn_child(&self.helper, &session, spec)
            .await
            .map_err(|e| ("error", e.message))?;
        log_since("spawn", t);
        Ok(Spawned::new(child, secrets, is_playback))
    }

    /// Drops the session and tells the core, unless `stream.close` already did.
    async fn end(&self, id: &str, reason: &str, message: String) {
        if lock(&self.live).remove(id).is_none() {
            return;
        }
        let ended = StreamEnded {
            session_id: id.to_string(),
            reason: Some(reason.to_string()),
            message: (!message.is_empty()).then_some(message),
        };
        if let Ok(params) = serde_json::to_value(&ended) {
            self.notify.notify(m::STREAM_ENDED, params).await;
        }
    }

    /// The supervisor loop for one session.
    async fn run(
        self,
        id: String,
        mut spec: Spec,
        first: Spawned,
        mut stop: oneshot::Receiver<()>,
    ) {
        let mut cur = Some(first);
        let mut exits: VecDeque<Instant> = VecDeque::new();
        let mut why: (&'static str, String) = ("error", String::new());
        let mut quick: Option<String> = None;
        loop {
            if let Some(run) = cur.take() {
                let (watched, last_ts) = Self::watch(run, &id, spec.job, &mut stop).await;
                match watched {
                    Watched::Stopped => return,
                    Watched::Finished => {
                        self.end(&id, "expired", "playback range finished".into())
                            .await;
                        return;
                    }
                    Watched::Failed {
                        reason: "auth",
                        message,
                        ..
                    } => {
                        self.end(&id, "auth", message).await;
                        return;
                    }
                    Watched::Failed {
                        reason,
                        message,
                        ran,
                    } => {
                        // The helper already retried a final VTM answer; a respawn would
                        // only wait for the same one.
                        if is_final_vtm_answer(&message)
                            || repeats_quick_failure(&mut quick, ran, &message)
                        {
                            self.end(&id, reason, message).await;
                            return;
                        }
                        why = (reason, message);
                        if let Job::Playback { begin, end } = spec.job
                            && let Some(delivered) = last_ts
                        {
                            let resume_begin = (delivered - PLAYBACK_RESPAWN_OVERLAP_SECS)
                                .max(begin)
                                .min(end - 1);
                            spec.job = Job::Playback {
                                begin: resume_begin,
                                end,
                            };
                        }
                    }
                }
            }
            let Some(delay) = failure_delay(&mut exits, Instant::now()) else {
                self.end(&id, why.0, std::mem::take(&mut why.1)).await;
                return;
            };
            tokio::select! {
                _ = &mut stop => return,
                _ = tokio::time::sleep(delay) => {}
            }
            let respawned = tokio::select! {
                _ = &mut stop => return,
                r = tokio::time::timeout(OPEN_TIMEOUT, self.respawn(&spec)) => r,
            };
            match respawned {
                Ok(Ok(run)) => cur = Some(run),
                Ok(Err(e)) => why = e,
                Err(_) => why = ("error", "timed out restarting the media helper".into()),
            }
        }
    }
}

/// `playback.list` params.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlaybackListParams {
    device_id: String,
    from: String,
    to: String,
    #[serde(default = "sd")]
    source: String,
}

/// `playback.open` params.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlaybackOpenParams {
    device_id: String,
    from: String,
    to: String,
    #[serde(default = "sd")]
    source: String,
    #[serde(default)]
    pipe_name: Option<String>,
    #[serde(default)]
    prefer: Vec<StreamKind>,
    #[serde(default)]
    key: Option<SecretValue>,
}

fn normalize_key(key: Option<SecretValue>) -> Option<SecretString> {
    key.map(|k| SecretString::from(k.secret))
        .filter(|k| !k.expose_secret().is_empty())
}

fn sd() -> String {
    "sd".to_string()
}

/// The helper's `search` answer.
#[derive(Deserialize)]
struct SearchOut {
    records: Vec<[i64; 2]>,
}

/// The live and playback sessions of one bridge process.
pub struct StreamManager {
    accounts: Arc<Accounts>,
    notify: Arc<dyn Notify>,
    helper: Option<HelperCmd>,
    live: Live,
    next: AtomicU64,
}

impl StreamManager {
    /// A manager that spawns `helper` (none: every open answers `NOT_SUPPORTED`).
    pub fn new(
        accounts: Arc<Accounts>,
        notify: Arc<dyn Notify>,
        helper: Option<HelperCmd>,
    ) -> Self {
        StreamManager {
            accounts,
            notify,
            helper,
            live: Arc::new(StdMutex::new(HashMap::new())),
            next: AtomicU64::new(1),
        }
    }

    /// `stream.open` (`prefer` must hold `pipe`; the descriptor is `kind: "pipe"`).
    pub async fn open(&self, params: Value) -> Result<Value, RpcError> {
        let p: StreamOpenParams = parse(m::STREAM_OPEN, params)?;
        if self.helper.is_none() {
            return Err(RpcError::new(NOT_SUPPORTED, NO_HELPER));
        }
        if !p.prefer.contains(&StreamKind::Pipe) {
            return Err(not_supported("stream kinds other than pipe"));
        }
        let pipe = validate_pipe(p.pipe_name.as_deref())?;
        let stream = stream_number(&p.stream)?;
        self.start(&p.device_id, stream, pipe, Job::Live, normalize_key(p.key))
            .await
    }

    /// `playback.open`: like `stream.open`, for a recorded range of the SD card.
    pub async fn playback_open(&self, params: Value) -> Result<Value, RpcError> {
        let p: PlaybackOpenParams = parse(m::PLAYBACK_OPEN, params)?;
        // Cloud recordings are listed only; the media helper cannot play them yet.
        if check_source(&p.source)? == Source::Cloud {
            return Err(not_supported("cloud playback"));
        }
        if !p.prefer.is_empty() && !p.prefer.contains(&StreamKind::Pipe) {
            return Err(not_supported("stream kinds other than pipe"));
        }
        let pipe = validate_pipe(p.pipe_name.as_deref())?;
        let (begin, end) = parse_range(&p.from, &p.to)?;
        self.start(
            &p.device_id,
            1,
            pipe,
            Job::Playback { begin, end },
            normalize_key(p.key),
        )
        .await
    }

    /// The helper, the camera serial and a validated cloud session for `device_id`.
    async fn prepare(&self, device_id: &str) -> Result<(HelperCmd, String, Session), RpcError> {
        let helper = self
            .helper
            .clone()
            .ok_or_else(|| RpcError::new(NOT_SUPPORTED, NO_HELPER))?;
        let device = self.accounts.device(device_id).await?;
        let serial = serial_of(&device.id)
            .map(str::to_owned)
            .ok_or_else(|| invalid_params("unknown device"))?;
        let t = Instant::now();
        let session = self
            .accounts
            .session_for(&serial)
            .await
            .map_err(|e| rpc_err(&e))?;
        log_since("session", t);
        Ok((helper, serial, session))
    }

    async fn start(
        &self,
        device_id: &str,
        stream: u8,
        pipe: String,
        job: Job,
        key: Option<SecretString>,
    ) -> Result<Value, RpcError> {
        let (helper, spec, run) = tokio::time::timeout(OPEN_TIMEOUT, async {
            let (helper, serial, session) = self.prepare(device_id).await?;
            let spec = Spec {
                serial,
                stream,
                pipe: Some(pipe.clone()),
                key,
                job,
            };
            let secrets = secrets_of(&session, spec.key.as_ref());
            let is_playback = matches!(spec.job, Job::Playback { .. });
            let t = Instant::now();
            let child = spawn_child(&helper, &session, &spec).await?;
            log_since("spawn", t);
            Ok::<_, RpcError>((helper, spec, Spawned::new(child, secrets, is_playback)))
        })
        .await
        .map_err(|_| RpcError::new(TIMEOUT, "timed out starting the stream"))??;

        let id = format!("s-{}", self.next.fetch_add(1, Ordering::Relaxed));
        let (stop_tx, stop_rx) = oneshot::channel();
        let sup = Sup {
            accounts: self.accounts.clone(),
            notify: self.notify.clone(),
            helper,
            live: self.live.clone(),
        };
        {
            // Spawn and insert under the lock: a supervisor that gives up at once finds its
            // entry to remove.
            let mut live = lock(&self.live);
            let task = tokio::spawn(sup.run(id.clone(), spec, run, stop_rx));
            live.insert(
                id.clone(),
                Running {
                    stop: stop_tx,
                    task,
                },
            );
        }
        to_json(&StreamOpenResult {
            session_id: id,
            kind: StreamKind::Pipe,
            url: pipe,
            auth: None,
            codec: WireCodec::H264,
            expires_at: None,
        })
    }

    /// `stream.close`: kills the helper and waits for it. An unknown id is not an error.
    pub async fn close(&self, params: Value) -> Result<Value, RpcError> {
        let p: SessionParams = parse(m::STREAM_CLOSE, params)?;
        let running = lock(&self.live).remove(&p.session_id);
        if let Some(running) = running {
            running.shutdown().await;
        }
        Ok(Value::Null)
    }

    /// `stream.keepalive`: a live session has no expiry, so the answer has no `expiresAt`.
    pub async fn keepalive(&self, params: Value) -> Result<Value, RpcError> {
        let p: SessionParams = parse(m::STREAM_KEEPALIVE, params)?;
        if lock(&self.live).contains_key(&p.session_id) {
            to_json(&KeepaliveResult { expires_at: None })
        } else {
            Err(invalid_params("unknown session"))
        }
    }

    /// `playback.list`: the SD-card recordings in a range, from the helper's `search`, or
    /// the cloud recordings when `source` is `cloud` and the camera has a cloud plan.
    pub async fn playback_list(&self, params: Value) -> Result<Value, RpcError> {
        let p: PlaybackListParams = parse(m::PLAYBACK_LIST, params)?;
        let source = check_source(&p.source)?;
        let (begin, end) = parse_range(&p.from, &p.to)?;
        let records = match source {
            Source::Sd => {
                tokio::time::timeout(SEARCH_TIMEOUT, self.search(&p.device_id, begin, end))
                    .await
                    .map_err(|_| RpcError::new(TIMEOUT, "timed out searching the SD card"))??
            }
            Source::Cloud => tokio::time::timeout(CLOUD_LIST_TIMEOUT, self.cloud(&p.device_id))
                .await
                .map_err(|_| RpcError::new(TIMEOUT, "timed out listing cloud recordings"))??,
        };
        let segments: Vec<Value> = clip_segments(&records, begin, end)
            .into_iter()
            .map(|(s, e)| json!({"from": rfc3339(s), "to": rfc3339(e)}))
            .collect();
        Ok(json!({ "segments": segments }))
    }

    /// The camera's cloud recordings; `NOT_SUPPORTED` without a cloud plan.
    async fn cloud(&self, device_id: &str) -> Result<Vec<[i64; 2]>, RpcError> {
        let device = self.accounts.device(device_id).await?;
        let planned = device
            .capabilities
            .playback
            .as_ref()
            .is_some_and(|pb| pb.cloud);
        if !planned {
            return Err(not_supported("cloud playback without a cloud plan"));
        }
        let serial = serial_of(&device.id)
            .ok_or_else(|| invalid_params(format!("unknown device {device_id}")))?;
        let videos = self
            .accounts
            .on_camera(serial, |api, s, serial| {
                Box::pin(async move { api.cloud_videos(&s, &serial).await })
            })
            .await
            .map_err(|e| rpc_err(&e))?;
        Ok(videos
            .into_iter()
            .map(|v| [v.start_unix, v.stop_unix])
            .collect())
    }

    async fn search(
        &self,
        device_id: &str,
        begin: i64,
        end: i64,
    ) -> Result<Vec<[i64; 2]>, RpcError> {
        let (helper, serial, session) = self.prepare(device_id).await?;
        let spec = Spec {
            serial,
            stream: 1,
            pipe: None,
            key: None,
            job: Job::Search { begin, end },
        };
        let mut child = spawn_child(&helper, &session, &spec).await?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| helper_error("media helper output unavailable"))?;
        let stderr = child
            .stderr
            .take()
            .ok_or_else(|| helper_error("media helper error output unavailable"))?;
        let secrets = secrets_of(&session, None);
        let (output, reason, status) = tokio::join!(
            read_search_output(stdout),
            read_reason(stderr, secrets.clone()),
            child.wait()
        );
        let output = output.map_err(|_| helper_error("media helper failed"))?;
        let status = status.map_err(|_| helper_error("media helper failed"))?;
        if !status.success() {
            log(
                "warn",
                "media helper search failed",
                json!({"reason": reason}),
            );
            let message = if reason.is_empty() {
                "media helper search failed".to_string()
            } else {
                reason
            };
            return Err(RpcError::new(VENDOR, message));
        }
        if output.len() > MAX_SEARCH_OUT {
            return Err(RpcError::new(VENDOR, "media helper answer too large"));
        }
        serde_json::from_slice::<SearchOut>(&output)
            .map(|s| s.records)
            .map_err(|_| RpcError::new(VENDOR, "media helper answer not understood"))
    }

    /// Stops every session and waits for its helper (shutdown, stdin EOF).
    pub async fn stop_all(&self) {
        let all: Vec<Running> = lock(&self.live).drain().map(|(_, r)| r).collect();
        let mut waits = Vec::with_capacity(all.len());
        for r in all {
            waits.push(tokio::spawn(r.shutdown()));
        }
        for w in waits {
            let _ = w.await;
        }
    }
}

/// Fuzz entry point: the helper-output and argument parsers of this module on arbitrary
/// bytes, as the helper's stderr and as RPC argument text.
pub(crate) fn exercise(data: &[u8]) {
    let secrets = [SecretString::from(
        String::from_utf8_lossy(data.split(|b| *b == b'\n').next().unwrap_or_default())
            .into_owned(),
    )];
    let _ = reason_of(data, &secrets);
    let _ = scrub(data, &secrets);
    let text = String::from_utf8_lossy(data);
    let mut lines = text.lines();
    for line in text.lines().take(64) {
        let _ = parse_progress(line);
        let _ = is_diagnostic(line);
        let _ = stage_of(line);
        let _ = reason_for(line);
        let _ = is_final_vtm_answer(line);
        let _ = validate_pipe(Some(line));
        let _ = stream_number(line);
        let _ = check_source(line);
        let _ = rfc3339(line.len() as i64);
    }
    let from = lines.next().unwrap_or_default();
    let to = lines.next().unwrap_or_default();
    let _ = parse_range(from, to);
    let nums: Vec<i64> = text
        .split(|c: char| !(c.is_ascii_digit() || c == '-'))
        .filter_map(|n| n.parse().ok())
        .collect();
    let records: Vec<[i64; 2]> = nums.as_chunks::<2>().0.to_vec();
    let _ = clip_segments(
        &records,
        nums.first().copied().unwrap_or(0),
        nums.last().copied().unwrap_or(0),
    );
    let mut exits = VecDeque::new();
    let now = Instant::now();
    for _ in 0..nums.len().min(32) {
        let _ = failure_delay(&mut exits, now);
    }
    let mut prev = None;
    let _ = repeats_quick_failure(
        &mut prev,
        Duration::from_millis(nums.first().map_or(0, |n| n.unsigned_abs() % 10_000)),
        &text,
    );
    let _ = repeats_quick_failure(&mut prev, Duration::ZERO, &text);
}

#[cfg(test)]
mod tests {
    use super::*;
    use camdeck_bridge::proto::codes::INVALID_PARAMS;

    #[tokio::test]
    async fn search_output_read_stops_one_byte_past_the_limit() {
        let (mut writer, reader) = tokio::io::duplex(MAX_SEARCH_OUT + 2);
        let write = tokio::spawn(async move {
            let _ = writer.write_all(&vec![b'x'; MAX_SEARCH_OUT + 2]).await;
        });
        let output = read_search_output(reader).await.unwrap();
        write.await.unwrap();
        assert_eq!(output.len(), MAX_SEARCH_OUT + 1);
    }

    fn pipe_err(name: Option<&str>) -> i32 {
        validate_pipe(name).unwrap_err().code
    }

    #[test]
    fn pipe_names_are_checked() {
        let good = r"\\.\pipe\camdeck-ezviz-0123abcd_X";
        assert_eq!(validate_pipe(Some(good)).unwrap(), good);
        for bad in [
            r"\\.\pipe\other-x",
            r"\\.\pipe\camdeck-",
            r"\\.\pipe\camdeck-a/b",
            r"\\.\pipe\camdeck-a\b",
            r"\\.\pipe\camdeck-..",
            r"\\.\pipe\camdeck-a b",
            r"C:\camdeck-x",
            "",
        ] {
            assert_eq!(pipe_err(Some(bad)), INVALID_PARAMS, "{bad}");
        }
        assert_eq!(pipe_err(None), INVALID_PARAMS);
        let long = format!("{PIPE_PREFIX}{}", "a".repeat(MAX_PIPE_NAME));
        assert_eq!(pipe_err(Some(&long)), INVALID_PARAMS);
    }

    #[test]
    fn streams_map_to_helper_numbers() {
        assert_eq!(stream_number("main").unwrap(), 1);
        assert_eq!(stream_number("sub").unwrap(), 2);
        for bad in ["", "third", "Main", "1"] {
            assert_eq!(stream_number(bad).unwrap_err().code, INVALID_PARAMS);
        }
    }

    #[test]
    fn ranges_are_checked() {
        let ok = parse_range("2026-01-01T00:00:00Z", "2026-01-01T01:00:00Z").unwrap();
        assert_eq!(ok.1 - ok.0, 3600);
        // The offset is honoured.
        let o = parse_range("2026-01-01T07:00:00+07:00", "2026-01-01T01:00:00Z").unwrap();
        assert_eq!(o, ok);
        let seven = parse_range("2026-01-01T00:00:00Z", "2026-01-08T00:00:00Z");
        assert!(seven.is_ok());
        for (a, b) in [
            ("2026-01-01T01:00:00Z", "2026-01-01T01:00:00Z"),
            ("2026-01-01T02:00:00Z", "2026-01-01T01:00:00Z"),
            ("2026-01-01T00:00:00Z", "2026-01-08T00:00:01Z"),
            ("1969-12-31T00:00:00Z", "1970-01-01T01:00:00Z"),
            ("yesterday", "2026-01-01T01:00:00Z"),
            ("2026-01-01T00:00:00Z", ""),
        ] {
            assert_eq!(
                parse_range(a, b).unwrap_err().code,
                INVALID_PARAMS,
                "{a} {b}"
            );
        }
    }

    #[test]
    fn sd_and_cloud_are_the_sources() {
        assert_eq!(check_source("sd").unwrap(), Source::Sd);
        assert_eq!(check_source("cloud").unwrap(), Source::Cloud);
        assert_eq!(check_source("usb").unwrap_err().code, INVALID_PARAMS);
    }

    #[test]
    fn segments_are_clipped_sorted_and_merged() {
        let recs = [
            [400, 500],
            [50, 150],
            [140, 200],
            [900, 950],
            [10, 10],
            [200, 210],
        ];
        let got = clip_segments(&recs, 100, 450);
        assert_eq!(got, vec![(100, 210), (400, 450)]);
        assert!(clip_segments(&[[1, 5]], 10, 20).is_empty());
        assert_eq!(rfc3339(0), "1970-01-01T00:00:00Z");
    }

    #[test]
    fn scrub_hides_secrets_and_cuts() {
        let secrets = vec![SecretString::from("SECRET-123".to_string())];
        let s = scrub(b"bad SECRET-123 here\r\n", &secrets);
        assert_eq!(s, "bad *** here");
        let long = "x".repeat(1000);
        assert_eq!(
            scrub(long.as_bytes(), &[]).chars().count(),
            MAX_REASON_CHARS
        );
        assert_eq!(scrub(b"a\x07b\x00c", &[]), "abc");
        assert_eq!(
            scrub(&[0xff, b'o', b'k'], &[]).trim_start_matches('\u{fffd}'),
            "ok"
        );
    }

    #[test]
    fn stderr_keeps_the_most_useful_line() {
        let secret: Vec<SecretString> = vec![SecretString::from("S3CRET".to_string())];
        // The real failure: diagnostic first, error last.
        let text = b"[ezviz-cas] integrity 0x2000\nerror: vtm start: connect refused\n";
        assert_eq!(reason_of(text, &secret), "vtm start: connect refused");
        // The last error line wins, a later plain line does not replace it.
        let text = b"error: first\nerror: pagelist: denied (1234)\nsome trailing note\n";
        assert_eq!(reason_of(text, &secret), "pagelist: denied (1234)");
        // No error line: the last plain line.
        assert_eq!(
            reason_of(b"one\ncamera offline\n", &secret),
            "camera offline"
        );
        // Only diagnostics: nothing, so the exit code is reported instead.
        assert_eq!(reason_of(b"[ezviz-cas] integrity 0x2000\n", &secret), "");
        assert_eq!(reason_of(b"", &secret), "");
        // Secrets never survive, also when they sit in the chosen line.
        assert_eq!(
            reason_of(
                b"[ezviz-cas] integrity 0x2000\nerror: token S3CRET bad\n",
                &secret
            ),
            "token *** bad"
        );
    }

    #[tokio::test]
    async fn helper_reason_skips_the_integrity_line() {
        // A helper that prints the diagnostic line first and its error last, like the real one.
        #[cfg(windows)]
        let mut cmd = {
            let mut c = Command::new("cmd");
            c.args([
                "/C",
                "echo [ezviz-cas] integrity 0x2000 1>&2 & echo error: vtm start: refused SID-9 1>&2 & exit /b 1",
            ]);
            c.creation_flags(CREATE_NO_WINDOW);
            c
        };
        #[cfg(not(windows))]
        let mut cmd = {
            let mut c = Command::new("sh");
            c.args([
                "-c",
                "echo '[ezviz-cas] integrity 0x2000' >&2; echo 'error: vtm start: refused SID-9' >&2; exit 1",
            ]);
            c
        };
        let child = cmd
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let secrets = vec![SecretString::from("SID-9".to_string())];
        let mut run = Spawned::new(child, secrets, false);
        let _ = run.child.wait().await;
        assert_eq!(run.finish_streams().await, "vtm start: refused ***");
    }

    #[test]
    fn stderr_text_picks_the_reason() {
        assert_eq!(reason_for("camera offline (fake)"), "offline");
        assert_eq!(reason_for("Account KICKED by another login"), "kicked");
        assert_eq!(reason_for("fake crash"), "error");
        assert_eq!(reason_for(""), "error");
    }

    #[test]
    fn respawns_back_off_then_give_up() {
        let t0 = Instant::now();
        let mut exits = VecDeque::new();
        let step = |exits: &mut VecDeque<Instant>, s: u64| {
            failure_delay(exits, t0 + Duration::from_secs(s))
        };
        assert_eq!(step(&mut exits, 0), Some(BACKOFF[0]));
        assert_eq!(step(&mut exits, 1), Some(BACKOFF[1]));
        assert_eq!(step(&mut exits, 3), Some(BACKOFF[2]));
        assert_eq!(step(&mut exits, 6), None);
        // Old failures stop counting after the window.
        let mut exits = VecDeque::new();
        assert!(step(&mut exits, 0).is_some());
        assert!(step(&mut exits, 1).is_some());
        assert!(step(&mut exits, 2).is_some());
        assert_eq!(step(&mut exits, 100), Some(BACKOFF[0]));
    }

    #[test]
    fn the_same_quick_failure_twice_ends_the_session() {
        let quick = Duration::from_millis(1800);
        let mut prev = None;
        assert!(!repeats_quick_failure(
            &mut prev,
            quick,
            "error: login 0x2000"
        ));
        assert!(repeats_quick_failure(
            &mut prev,
            quick,
            "error: login 0x2000"
        ));
        // A different message restarts the count.
        let mut prev = None;
        assert!(!repeats_quick_failure(&mut prev, quick, "error: a"));
        assert!(!repeats_quick_failure(&mut prev, quick, "error: b"));
        assert!(repeats_quick_failure(&mut prev, quick, "error: b"));
        // A helper that ran a while broke later, not at the start: keep respawning.
        let mut prev = None;
        assert!(!repeats_quick_failure(&mut prev, quick, "error: a"));
        assert!(!repeats_quick_failure(&mut prev, QUICK_EXIT, "error: a"));
        assert!(!repeats_quick_failure(&mut prev, quick, "error: a"));
    }

    #[test]
    fn job_arguments_follow_the_helper_cli() {
        assert_eq!(Job::Live.args(), vec!["live"]);
        assert_eq!(
            Job::Playback { begin: 5, end: 9 }.args(),
            vec!["playback", "--begin", "5", "--end", "9"]
        );
        assert_eq!(
            Job::Search { begin: 5, end: 9 }.args(),
            vec!["search", "--begin", "5", "--end", "9"]
        );
    }

    #[test]
    fn helper_request_carries_secrets_only_on_stdin() {
        let session = Session {
            session_id: SecretString::from("SID-1".to_string()),
            refresh_session_id: SecretString::from("RSID-1".to_string()),
            api_domain: "api.invalid".to_string(),
            feature_code: "feat".to_string(),
        };
        let spec = Spec {
            serial: "S1".into(),
            stream: 2,
            pipe: Some(r"\\.\pipe\camdeck-x".into()),
            key: None,
            job: Job::Live,
        };
        let line = request_bytes(&session, &spec);
        assert_eq!(line.last(), Some(&b'\n'));
        let v: Value = serde_json::from_slice(&line).unwrap();
        assert_eq!(v["session_id"], "SID-1");
        assert_eq!(v["rf_session_id"], "RSID-1");
        assert_eq!(
            (v["stream"].as_u64(), v["channel"].as_u64()),
            (Some(2), Some(1))
        );
        assert_eq!(v["serial"], "S1");
        assert_eq!(v["pipe"], r"\\.\pipe\camdeck-x");
        assert!(v.get("key").is_none());
        // The debug text of the session never shows a secret.
        assert!(!format!("{session:?}").contains("SID-1"));
    }

    #[test]
    fn stage_lines_give_a_known_name_and_milliseconds_only() {
        assert_eq!(
            stage_of("[ezviz-cas] stage vtm_start 412ms"),
            Some(("vtm_start", 412))
        );
        assert_eq!(
            stage_of("[ezviz-cas] stage first_packet 0ms\r\n"),
            Some(("first_packet", 0))
        );
        for bad in [
            "[ezviz-cas] stage C12345678 10ms",
            "[ezviz-cas] stage cloud 10ms extra",
            "[ezviz-cas] stage cloud -1ms",
            "[ezviz-cas] stage cloud ms",
            "[ezviz-cas] stage cloud 10",
            "[ezviz-cas] stage cloud 1e3ms",
            "stage cloud 10ms",
            "error: vtm: camera offline or asleep (5404)",
        ] {
            assert_eq!(stage_of(bad), None, "{bad}");
        }
    }

    #[test]
    fn stage_logs_carry_no_ids() {
        crate::log::start_capture();
        log_stage("vtm_start", 412);
        log_since("session", Instant::now());
        // The sink is process-wide: other tests may log too, so look at these lines only.
        let logs: Vec<String> = crate::log::take_captured()
            .into_iter()
            .filter(|l| l.contains("stream open stage"))
            .collect();
        assert!(logs.iter().any(|l| l.contains(r#""ms":412"#)), "{logs:?}");
        assert!(
            logs.iter().any(|l| l.contains(r#""stage":"session""#)),
            "{logs:?}"
        );
        for text in &logs {
            for id in ["session_id", "serial", "device", "\"s-"] {
                assert!(!text.contains(id), "{text}");
            }
        }
    }

    #[test]
    fn final_vtm_answers_are_not_respawned() {
        for m in [
            "vtm: camera offline or asleep (5404)",
            "vtm: camera did not answer in time (5405)",
            "vtm: camera privacy mode is on (5409)",
            "vtm: too many viewers on this camera (5546)",
            "vtm: stream token rejected (5406)",
        ] {
            assert!(is_final_vtm_answer(m), "{m}");
            // 5404 still reads as offline on the tile.
        }
        assert_eq!(
            reason_for("vtm: camera offline or asleep (5404)"),
            "offline"
        );
        for m in [
            "vtm: connect failed",
            "vtm: stream info result 1",
            "media helper exited with code 1",
            "pagelist: (5404) http",
        ] {
            assert!(!is_final_vtm_answer(m), "{m}");
        }
    }

    #[test]
    fn reason_for_maps_encryption_key_to_auth() {
        assert_eq!(reason_for("encryption key wrong or missing"), "auth");
        assert_eq!(reason_for("bad Encrypt Key for device"), "auth");
        assert_eq!(reason_for("invalid verification code"), "auth");
    }

    #[test]
    fn key_is_passed_to_helper_and_scrubbed_from_stderr() {
        let session = Session {
            session_id: SecretString::from("SID-1".to_string()),
            refresh_session_id: SecretString::from("RSID-1".to_string()),
            api_domain: "api.invalid".to_string(),
            feature_code: "feat".to_string(),
        };
        let spec = Spec {
            serial: "S1".into(),
            stream: 1,
            pipe: Some(r"\\.\pipe\camdeck-x".into()),
            key: Some(SecretString::from("FAKE-CODE-123".to_string())),
            job: Job::Live,
        };
        let line = request_bytes(&session, &spec);
        let v: Value = serde_json::from_slice(&line).unwrap();
        assert_eq!(v["key"], "FAKE-CODE-123");
        assert!(!format!("{spec:?}").contains("FAKE-CODE-123"));

        let secrets = secrets_of(&session, spec.key.as_ref());
        let cleaned = scrub(b"encryption key FAKE-CODE-123 rejected\r\n", &secrets);
        assert_eq!(cleaned, "encryption key *** rejected");
    }

    #[tokio::test]
    async fn auth_failure_ends_stream_immediately_without_respawn() {
        use std::collections::BTreeMap;

        use camdeck_bridge::proto::methods::LoginValue;
        use tokio::sync::Mutex as AsyncMutex;

        use crate::api::BoxFut;
        use crate::api::fake::{FakeApi, FakeDevice, FakeFixture};
        use crate::fake_helper::BAD_KEY_SERIAL;

        #[derive(Default)]
        struct Recorder {
            sent: AsyncMutex<Vec<(&'static str, Value)>>,
        }

        impl Notify for Recorder {
            fn notify<'a>(&'a self, method: &'static str, params: Value) -> BoxFut<'a, ()> {
                Box::pin(async move { self.sent.lock().await.push((method, params)) })
            }
        }

        let mut fixture = FakeFixture::standard();
        fixture.devices = Some(vec![FakeDevice {
            serial: BAD_KEY_SERIAL.to_string(),
            name: "Encrypted".into(),
            model: None,
            firmware: None,
            online: true,
            ptz: false,
            presets: vec![],
            switches: vec![],
            siren: false,
            alarm_light: false,
            image_flip: false,
            ..FakeDevice::default()
        }]);
        let api = Arc::new(FakeApi::from_fixture(fixture));
        let rec = Arc::new(Recorder::default());
        let accounts = Accounts::new(api.clone(), rec.clone());
        let start = accounts.login_start();
        let login_id = start["loginId"].as_str().unwrap().to_string();
        let creds: BTreeMap<String, SecretValue> = serde_json::from_value(
            accounts
                .login_submit(
                    &login_id,
                    &BTreeMap::from([
                        ("account".into(), LoginValue::Text("fake-user".into())),
                        (
                            "password".into(),
                            LoginValue::Secret(SecretValue {
                                secret: "FAKE-PASSWORD".into(),
                            }),
                        ),
                    ]),
                )
                .await
                .unwrap()["credentials"]
                .clone(),
        )
        .unwrap();
        accounts.connect("ezv-12b2ace6cd5e", &creds).await;
        let calls_before = api.calls().len();

        #[cfg(windows)]
        let mut cmd = {
            let mut c = Command::new("cmd");
            c.args([
                "/C",
                "echo encryption key wrong or missing 1>&2 & exit /b 5",
            ]);
            c.creation_flags(CREATE_NO_WINDOW);
            c
        };
        #[cfg(not(windows))]
        let mut cmd = {
            let mut c = Command::new("sh");
            c.args(["-c", "echo 'encryption key wrong or missing' >&2; exit 5"]);
            c
        };
        let child = cmd
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let first = Spawned::new(child, Vec::new(), false);

        let live: Live = Arc::new(StdMutex::new(HashMap::new()));
        let (dummy_stop, _dummy_rx) = oneshot::channel();
        lock(&live).insert(
            "s-auth".into(),
            Running {
                stop: dummy_stop,
                task: tokio::spawn(async {}),
            },
        );
        let sup = Sup {
            accounts,
            notify: rec.clone(),
            helper: HelperCmd::real("does-not-exist"),
            live: live.clone(),
        };
        let spec = Spec {
            serial: BAD_KEY_SERIAL.to_string(),
            stream: 1,
            pipe: Some(r"\\.\pipe\camdeck-auth".into()),
            key: None,
            job: Job::Live,
        };
        let (_stop_tx, stop_rx) = oneshot::channel();
        tokio::time::timeout(
            Duration::from_secs(2),
            sup.run("s-auth".into(), spec, first, stop_rx),
        )
        .await
        .expect("auth failure ends immediately without backoff");

        assert_eq!(api.calls().len(), calls_before, "no respawn attempted");
        assert!(lock(&live).is_empty());
        let sent = rec.sent.lock().await;
        let ended = sent
            .iter()
            .filter(|(method, _)| *method == m::STREAM_ENDED)
            .collect::<Vec<_>>();
        assert_eq!(ended.len(), 1);
        assert_eq!(ended[0].1["sessionId"], "s-auth");
        assert_eq!(ended[0].1["reason"], "auth");
        assert!(
            ended[0].1["message"]
                .as_str()
                .unwrap_or_default()
                .contains("encryption key")
        );
    }
}
