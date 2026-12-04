//! Owner: T13. Bridge stderr capture: redaction, line cut, rate and daily limits (bp §11).

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use camdeck_core::secret::SecretString;
use secrecy::ExposeSecret;
use tokio::io::{AsyncBufRead, AsyncBufReadExt};
use tokio::time::Instant;

/// Longest line written; the rest is cut after redaction.
pub const MAX_LINE: usize = 8 * 1024;
/// Bytes accepted per one-second window.
pub const RATE_PER_SEC: usize = 64 * 1024;
/// Bytes written per UTC day.
pub const DAILY_CAP: u64 = 10_000_000;
/// Written once when the daily cap is reached.
const CAP_NOTICE: &str = "[… daily stderr limit reached]\n";
/// Line bytes allowed per day, leaving room for the notice inside [`DAILY_CAP`].
const DAILY_DATA_LIMIT: u64 = DAILY_CAP - CAP_NOTICE.len() as u64;
/// Bytes of one line kept in memory while reading; longer lines are discarded beyond this
/// (see [`Redactor::redact_cut`] for what happens to a secret that straddles the cut).
const READ_LINE_CAP: usize = 64 * 1024;
/// Lines queued between the async reader and the blocking file writer.
const WRITE_QUEUE: usize = 256;
/// Wait before the log file is tried again after a failed open or write.
const RETRY_AFTER_FAILURE: Duration = Duration::from_secs(30);

const MASK: &str = "[REDACTED]";

/// UTC day number (days since the Unix epoch) of `t`.
fn utc_day(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() / 86_400)
}

/// Masks secrets in text. Clones share the registered values.
#[derive(Clone, Default)]
pub struct Redactor {
    secrets: Arc<Mutex<Vec<String>>>,
}

impl std::fmt::Debug for Redactor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Redactor").finish_non_exhaustive()
    }
}

impl Redactor {
    /// Registers an exact value to mask from now on. Empty values are ignored.
    pub fn add_secret(&self, s: &SecretString) {
        let v = s.expose_secret();
        if v.is_empty() {
            return;
        }
        let mut secrets = self.secrets.lock().unwrap_or_else(PoisonError::into_inner);
        if !secrets.iter().any(|x| x == v) {
            secrets.push(v.to_owned());
            // Longest first, so a secret that contains another is masked whole.
            secrets.sort_by_key(|x| std::cmp::Reverse(x.len()));
        }
    }

    /// Redacts a line that was cut after `cut` at an arbitrary byte, then drops a trailing
    /// partial secret: the end of `cut` that equals the start of a registered value is what
    /// is left of a secret split by the cut, and redaction cannot match half a value.
    fn redact_cut(&self, cut: &[u8]) -> String {
        let mut out = self.redact(&String::from_utf8_lossy(cut));
        let secrets = self.secrets.lock().unwrap_or_else(PoisonError::into_inner);
        let partial = secrets
            .iter()
            .filter_map(|s| {
                // Longest proper prefix of `s` that `out` ends with (the longest also covers
                // every shorter one, which is a suffix of it).
                (1..s.len())
                    .rev()
                    .filter(|&k| s.is_char_boundary(k))
                    .find(|&k| out.ends_with(&s[..k]))
            })
            .max()
            .unwrap_or(0);
        out.truncate(out.len() - partial);
        out
    }

    /// `line` with every `"secret":"…"` JSON value and every registered value masked.
    pub fn redact(&self, line: &str) -> String {
        let mut out = mask_secret_fields(line);
        let secrets = self.secrets.lock().unwrap_or_else(PoisonError::into_inner);
        for s in secrets.iter() {
            if out.contains(s.as_str()) {
                out = out.replace(s.as_str(), MASK);
            }
        }
        out
    }
}

/// Replaces the string value after each `"secret"` key (whitespace allowed around `:`).
/// Also handles the escaped form `\"secret\"` inside JSON strings.
fn mask_secret_fields(line: &str) -> String {
    const KEY: &str = "\"secret\"";
    const ESCAPED_KEY: &str = "\\\"secret\\\"";
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(pos) = find_secret_key(rest) {
        let (key_len, is_escaped) = match rest[pos..].starts_with(ESCAPED_KEY) {
            true => (ESCAPED_KEY.len(), true),
            false => (KEY.len(), false),
        };
        let after_key = pos + key_len;
        out.push_str(&rest[..after_key]);
        rest = &rest[after_key..];
        let trimmed = rest.trim_start();
        let Some(after_colon) = trimmed.strip_prefix(':') else {
            continue;
        };
        let value = after_colon.trim_start();
        if is_escaped {
            // For escaped form, expect escaped opening quote: \"
            let Some(body) = value.strip_prefix('\\') else {
                continue;
            };
            let Some(body) = body.strip_prefix('"') else {
                continue;
            };
            // Copy separator verbatim, then skip body up to closing escaped quote.
            out.push_str(&rest[..rest.len() - value.len()]);
            out.push('\\');
            out.push('"');
            out.push_str(MASK);
            if let Some(i) = find_closing_escaped_quote(body) {
                out.push('\\');
                out.push('"');
                rest = &body[i + 2..]; // skip the closing \"
            } else {
                rest = "";
            }
        } else {
            // Non-escaped form (original logic).
            let Some(body) = value.strip_prefix('"') else {
                continue;
            };
            out.push_str(&rest[..rest.len() - value.len()]);
            out.push('"');
            out.push_str(MASK);
            let mut end = None;
            let mut escaped = false;
            for (i, c) in body.char_indices() {
                match c {
                    _ if escaped => escaped = false,
                    '\\' => escaped = true,
                    '"' => {
                        end = Some(i);
                        break;
                    }
                    _ => {}
                }
            }
            match end {
                Some(i) => {
                    out.push('"');
                    rest = &body[i + 1..];
                }
                None => rest = "",
            }
        }
    }
    out.push_str(rest);
    out
}

fn find_secret_key(s: &str) -> Option<usize> {
    // Find the earliest occurrence of either the plain or escaped key.
    let plain = s.find("\"secret\"");
    let escaped = s.find("\\\"secret\\\"");
    match (plain, escaped) {
        (Some(p), Some(e)) => Some(p.min(e)),
        (Some(p), None) => Some(p),
        (None, Some(e)) => Some(e),
        (None, None) => None,
    }
}

/// Finds the closing `\"` of a JSON string nested inside another JSON string. `body` starts
/// right after the opening `\"`. Outer escapes are decoded first (`\\` is `\`, `\"` is `"`),
/// then the inner string ends at the first decoded `"` not escaped by a decoded `\`.
/// Returns the byte index of the `\` of the closing `\"`, or `None` when the outer string
/// ends (a bare `"`) or the line ends first.
fn find_closing_escaped_quote(body: &str) -> Option<usize> {
    let bytes = body.as_bytes();
    let mut inner_escaped = false;
    let mut i = 0;
    while i < bytes.len() {
        let (decoded, width) = match bytes[i] {
            b'\\' => (bytes.get(i + 1).copied()?, 2),
            b'"' => return None,
            b => (b, 1),
        };
        match decoded {
            _ if inner_escaped => inner_escaped = false,
            b'\\' if width == 2 => inner_escaped = true,
            b'"' if width == 2 => return Some(i),
            _ => {}
        }
        i += width;
    }
    None
}

/// Writes one bridge's redacted stderr lines to a log file within the limits.
pub struct StderrSink {
    path: PathBuf,
    redactor: Redactor,
    file: Option<File>,
    window_start: Option<Instant>,
    window_bytes: usize,
    dropped: u64,
    day: u64,
    day_bytes: u64,
    day_capped: bool,
    /// After a failed open or write: no new attempt before this instant.
    blocked_until: Option<Instant>,
    /// Bytes given up while blocked since the last failure.
    lost_bytes: u64,
    /// How long to wait before trying the file again after a failure.
    retry_every: Duration,
}

impl StderrSink {
    pub fn new(path: PathBuf, redactor: Redactor) -> Self {
        Self {
            path,
            redactor,
            file: None,
            window_start: None,
            window_bytes: 0,
            dropped: 0,
            day: 0,
            day_bytes: 0,
            day_capped: false,
            blocked_until: None,
            lost_bytes: 0,
            retry_every: RETRY_AFTER_FAILURE,
        }
    }

    /// The log file name, for a notice (the directory is the owner's data folder).
    fn file_name(&self) -> String {
        self.path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
    }

    /// Tells the owner, in the app log, that this bridge's own log has stopped or is cut. The
    /// bridge cannot say so itself: its stderr is the thing that is not being kept.
    fn notice(&self, what: &str, detail: &str) {
        let file = self.file_name();
        tracing::warn!(file = %file, detail = %detail, "{what}");
        #[cfg(test)]
        NOTICES.with(|n| n.borrow_mut().push(format!("{what}: {detail}")));
    }

    /// Where the previous log goes when the file is rotated: `<name>.1`, next to the log.
    fn rotated_path(&self) -> PathBuf {
        let mut name = self.path.clone().into_os_string();
        name.push(".1");
        PathBuf::from(name)
    }

    /// Starts UTC `day` for the log file, so its length on disk is the bytes of that day only.
    ///
    /// The file holds one day. When it holds an earlier day (it was last modified on an earlier
    /// UTC day, or this sink wrote it before the day rolled over), or when it is bigger than
    /// [`DAILY_CAP`] (a file grown across days by an older release), it is renamed to
    /// `<name>.1`, replacing any older one, and the log starts empty. At most one old file is
    /// kept. A restarted bridge gets a new sink on the same path (BR-02) and keeps today's
    /// file, so the daily budget starts from what is on disk, not from zero.
    ///
    /// When the rename fails (for example the file is locked) logging goes on in the same
    /// file with a fresh budget for today and one notice says why; the next day tries again.
    fn start_day(&mut self, day: u64) -> io::Result<()> {
        let rolled_over = self.day != 0;
        self.day = day;
        self.day_bytes = 0;
        self.day_capped = false;
        let Ok(meta) = std::fs::metadata(&self.path) else {
            return Ok(());
        };
        let len = meta.len();
        let earlier_day = rolled_over || meta.modified().is_ok_and(|m| utc_day(m) < day);
        if !(len > 0 && (earlier_day || len > DAILY_CAP)) {
            self.day_bytes = len;
            // Past the limit already (the notice, if any, is in the file): stay silent.
            self.day_capped = len > DAILY_DATA_LIMIT;
            if self.day_capped {
                // Say so in the app log, once, or the log just looks dead.
                self.notice(
                    "bridge log is already at its daily limit and takes no more lines today",
                    &format!("{len} bytes on disk, limit {DAILY_CAP}"),
                );
            }
            return Ok(());
        }
        // Close our handle first so nothing keeps the old file open under the new name.
        self.file = None;
        match std::fs::rename(&self.path, self.rotated_path()) {
            Ok(()) => Ok(()),
            Err(e) => {
                self.notice(
                    "bridge log rotation failed; logging goes on in the old file",
                    &e.to_string(),
                );
                let notice = format!("[… could not rotate the old log: {e}]\n");
                self.day_bytes = notice.len() as u64;
                // Best effort: the lines that follow are still tried.
                let _ = self.raw_write(&notice);
                Ok(())
            }
        }
    }

    /// Copies `r` line by line until EOF, then writes any pending drop marker.
    ///
    /// Reading stays on the async task; the blocking file writes run on a
    /// `spawn_blocking` thread fed through a bounded channel (BR-13), so a slow disk
    /// never stalls the executor. When the queue is full the reader waits, which
    /// back-pressures the child's stderr pipe instead of growing memory.
    pub async fn run<R: AsyncBufRead + Unpin>(self, mut r: R) -> io::Result<()> {
        let (tx, mut rx) = tokio::sync::mpsc::channel::<Vec<u8>>(WRITE_QUEUE);
        let redactor = self.redactor.clone();
        let mut sink = self;
        let writer = tokio::task::spawn_blocking(move || {
            let mut res = Ok(());
            while let Some(line) = rx.blocking_recv() {
                // A failed write is reported by the sink, which tries the file again after a
                // pause; keep draining either way so the reader (and the child) never block.
                if let Err(e) = sink.write_bytes(&line)
                    && res.is_ok()
                {
                    res = Err(e);
                }
            }
            let finished = sink.finish();
            res.and(finished)
        });
        let read = read_lines(&mut r, &tx, &redactor).await;
        if let Err(e) = &read {
            tracing::warn!(kind = ?e.kind(), "reading a bridge's stderr failed; its log ends here");
        }
        drop(tx);
        let written = writer.await.map_err(io::Error::other)?;
        read.and(written)
    }

    fn write_bytes(&mut self, raw: &[u8]) -> io::Result<()> {
        let text = String::from_utf8_lossy(raw);
        self.write_line(text.trim_end_matches('\r'))
    }

    pub fn write_line(&mut self, line: &str) -> io::Result<()> {
        self.write_line_at(line, Instant::now(), SystemTime::now())
    }

    /// `write_line` with explicit clocks, for tests.
    pub fn write_line_at(&mut self, line: &str, now: Instant, wall: SystemTime) -> io::Result<()> {
        // Redact before cutting so a secret split by the cut cannot leak its first half.
        let mut text = self.redactor.redact(line);
        if text.len() > MAX_LINE {
            let mut cut = MAX_LINE;
            while !text.is_char_boundary(cut) {
                cut -= 1;
            }
            text.truncate(cut);
        }
        text.push('\n');

        let window_over = self
            .window_start
            .is_none_or(|s| now.saturating_duration_since(s) >= Duration::from_secs(1));
        if window_over {
            self.flush_marker(wall)?;
            self.window_start = Some(now);
            self.window_bytes = 0;
        }
        if self.window_bytes + text.len() > RATE_PER_SEC {
            self.dropped += text.len() as u64;
            return Ok(());
        }
        self.window_bytes += text.len();
        self.append(&text, wall)
    }

    /// Writes the pending `[… N bytes dropped]` marker, if any.
    pub fn finish(&mut self) -> io::Result<()> {
        self.flush_marker(SystemTime::now())
    }

    fn flush_marker(&mut self, wall: SystemTime) -> io::Result<()> {
        if self.dropped == 0 {
            return Ok(());
        }
        let marker = format!("[… {} bytes dropped]\n", self.dropped);
        self.dropped = 0;
        self.append(&marker, wall)
    }

    /// Appends `text` unless today's cap is reached; writes one notice when it is.
    fn append(&mut self, text: &str, wall: SystemTime) -> io::Result<()> {
        let day = utc_day(wall);
        if day != self.day {
            self.start_day(day)?;
        }
        if self.day_capped {
            return Ok(());
        }
        if self.day_bytes + text.len() as u64 > DAILY_DATA_LIMIT {
            self.day_capped = true;
            self.notice(
                "bridge log reached its daily limit and takes no more lines today",
                &format!("limit {DAILY_CAP} bytes"),
            );
            return self.raw_write(CAP_NOTICE);
        }
        self.day_bytes += text.len() as u64;
        self.raw_write(text)
    }

    /// Writes `text` to the log file. A failed open or write drops the handle, tells the app
    /// log once, and lets lines go (counted) for [`RETRY_AFTER_FAILURE`] before the file is
    /// opened again, so a locked or briefly missing file does not end the log for good.
    fn raw_write(&mut self, text: &str) -> io::Result<()> {
        if let Some(until) = self.blocked_until {
            if Instant::now() < until {
                self.lost_bytes += text.len() as u64;
                return Ok(());
            }
            self.blocked_until = None;
        }
        match self.try_write(text) {
            Ok(()) => {
                if self.lost_bytes > 0 {
                    let lost = std::mem::take(&mut self.lost_bytes);
                    self.notice(
                        "bridge log is being written again",
                        &format!("{lost} bytes were lost meanwhile"),
                    );
                }
                Ok(())
            }
            Err(e) => {
                self.file = None;
                self.blocked_until = Some(Instant::now() + self.retry_every);
                self.lost_bytes += text.len() as u64;
                // Only the error kind and OS code: a message can carry the path.
                self.notice(
                    "writing the bridge log failed; it will be tried again",
                    &format!(
                        "kind {:?}, os error {}, retry in {} s",
                        e.kind(),
                        e.raw_os_error()
                            .map_or_else(|| "none".into(), |c| c.to_string()),
                        self.retry_every.as_secs()
                    ),
                );
                Err(e)
            }
        }
    }

    fn try_write(&mut self, text: &str) -> io::Result<()> {
        if self.file.is_none() {
            if let Some(parent) = self.path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            self.file = Some(
                OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&self.path)?,
            );
        }
        #[cfg(test)]
        WRITES_HERE.with(|n| n.set(n.get() + 1));
        match self.file.as_mut() {
            Some(f) => f.write_all(text.as_bytes()),
            None => Ok(()),
        }
    }
}

/// Splits `r` into lines (each cut to [`READ_LINE_CAP`]) and queues them for the writer.
async fn read_lines<R: AsyncBufRead + Unpin>(
    r: &mut R,
    tx: &tokio::sync::mpsc::Sender<Vec<u8>>,
    redactor: &Redactor,
) -> io::Result<()> {
    let mut line = Vec::new();
    let mut overflow = false;
    loop {
        let buf = r.fill_buf().await?;
        if buf.is_empty() {
            if overflow {
                line = redactor.redact_cut(&line).into_bytes();
            }
            if !line.is_empty() {
                let _ = tx.send(line).await;
            }
            return Ok(());
        }
        let (chunk, newline) = match buf.iter().position(|&b| b == b'\n') {
            Some(i) => (&buf[..i], Some(i + 1)),
            None => (buf, None),
        };
        let room = READ_LINE_CAP.saturating_sub(line.len());
        if chunk.len() > room {
            overflow = true;
        }
        line.extend_from_slice(&chunk[..chunk.len().min(room)]);
        let used = newline.unwrap_or(buf.len());
        r.consume(used);
        if newline.is_some() {
            if overflow {
                tracing::debug!("bridge stderr line longer than {READ_LINE_CAP} bytes cut");
                line = redactor.redact_cut(&line).into_bytes();
            }
            if tx.send(std::mem::take(&mut line)).await.is_err() {
                return Ok(());
            }
            overflow = false;
        }
    }
}

#[cfg(test)]
thread_local! {
    /// File writes made on the current thread, so a test can see where writes run.
    static WRITES_HERE: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    /// The notices sent to the app log on the current thread.
    static NOTICES: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stderr_redacts_and_rate_limits() {
        let r = Redactor::default();
        r.add_secret(&"FAKE-TOKEN".into());
        assert_eq!(
            r.redact(r#"x {"secret":"abc"} FAKE-TOKEN"#),
            r#"x {"secret":"[REDACTED]"} [REDACTED]"#
        );
        assert_eq!(
            r.redact(r#"{"secret" : "a\"b", "n":1}"#),
            r#"{"secret" : "[REDACTED]", "n":1}"#
        );
        assert_eq!(
            r.redact(r#"{"secret":"unterminated"#),
            r#"{"secret":"[REDACTED]"#
        );
        assert_eq!(r.redact(r#""secret": 5"#), r#""secret": 5"#);

        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("logs").join("bridge.log");
        let mut sink = StderrSink::new(path.clone(), r.clone());
        let t0 = Instant::now();
        let wall = SystemTime::now();
        let line = "y".repeat(1023);
        for _ in 0..200 {
            sink.write_line_at(&line, t0, wall).unwrap();
        }
        sink.write_line_at("SENTINEL-7f3a9c-DO-NOT-LEAK FAKE-TOKEN", t0, wall)
            .unwrap();
        sink.finish().unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let mut lines: Vec<&str> = text.lines().collect();
        let marker = lines.pop().unwrap();
        assert!(
            marker.starts_with("[… ") && marker.ends_with(" bytes dropped]"),
            "{marker}"
        );
        let body: usize = lines.iter().map(|l| l.len() + 1).sum();
        assert!(body <= RATE_PER_SEC, "{body}");
        assert_eq!(lines.len(), 64);
        assert!(!text.contains("FAKE-TOKEN"));
    }

    #[test]
    fn stderr_cuts_long_lines_and_new_window_resets() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("b.log");
        let mut sink = StderrSink::new(path.clone(), Redactor::default());
        let t0 = Instant::now();
        let wall = SystemTime::now();
        sink.write_line_at(&"é".repeat(MAX_LINE), t0, wall).unwrap();
        for _ in 0..100 {
            sink.write_line_at(&"z".repeat(1000), t0, wall).unwrap();
        }
        sink.write_line_at("next", t0 + Duration::from_secs(1), wall)
            .unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert!(lines[0].len() <= MAX_LINE);
        assert!(lines.iter().any(|l| l.ends_with("bytes dropped]")));
        assert_eq!(*lines.last().unwrap(), "next");
    }

    #[test]
    fn stderr_daily_cap_writes_one_notice() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("b.log");
        let mut sink = StderrSink::new(path.clone(), Redactor::default());
        let t0 = Instant::now();
        let wall = UNIX_EPOCH + Duration::from_secs(86_400 * 20_000);
        let line = "q".repeat(MAX_LINE - 1);
        // 64 KiB per fake second, so 160 seconds are enough to pass 10 MB.
        for sec in 0..200u64 {
            for _ in 0..8 {
                sink.write_line_at(&line, t0 + Duration::from_secs(sec), wall)
                    .unwrap();
            }
        }
        let size = std::fs::metadata(&path).unwrap().len();
        assert!(size <= DAILY_CAP + 100, "{size}");
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text.matches("daily stderr limit reached").count(), 1);
        // The app log hears of it too, once.
        let said = notices();
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].starts_with("bridge log reached its daily limit"));
        // A new day starts a fresh budget.
        sink.write_line_at(
            "tomorrow",
            t0 + Duration::from_secs(500),
            wall + Duration::from_secs(86_400),
        )
        .unwrap();
        assert!(
            std::fs::read_to_string(&path)
                .unwrap()
                .ends_with("tomorrow\n")
        );
    }

    fn notices() -> Vec<String> {
        NOTICES.with(|n| n.borrow().clone())
    }

    #[test]
    fn stderr_log_already_over_the_cap_at_start_is_reported_not_silent() {
        // The state that made a bridge's log go quiet after an in-place upgrade: today's file
        // is already at the daily limit when the new process starts. It must say so.
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("b.log");
        let full = vec![b'x'; usize::try_from(DAILY_DATA_LIMIT).unwrap() + 1];
        std::fs::write(&path, &full).unwrap();
        let mut sink = StderrSink::new(path.clone(), Redactor::default());
        let t0 = Instant::now();
        let wall = SystemTime::now();
        sink.write_line_at("first", t0, wall).unwrap();
        sink.write_line_at("second", t0, wall).unwrap();
        assert_eq!(
            std::fs::metadata(&path).unwrap().len(),
            full.len() as u64,
            "nothing is added"
        );
        let said = notices();
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].starts_with("bridge log is already at its daily limit"));
        assert!(!said[0].contains("first"), "no log content in a notice");
    }

    #[test]
    fn stderr_write_failure_is_reported_then_retried() {
        let tmp = tempfile::tempdir().unwrap();
        let blocker = tmp.path().join("blocker");
        std::fs::write(&blocker, "x").unwrap();
        // The parent of the log is a file, so the log cannot be opened.
        let path = blocker.join("b.log");
        let mut sink = StderrSink::new(path.clone(), Redactor::default());
        sink.retry_every = Duration::from_secs(3600);
        let t0 = Instant::now();
        let wall = SystemTime::now();

        assert!(sink.write_line_at("one", t0, wall).is_err());
        // During the pause a line is given up (counted), without a new error or notice.
        sink.write_line_at("two", t0, wall).unwrap();
        let said = notices();
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].starts_with("writing the bridge log failed"));
        assert!(
            !said[0].contains("blocker") && !said[0].contains("b.log"),
            "a notice carries no path: {}",
            said[0]
        );
        assert_eq!(sink.lost_bytes, 8, "one and two with their newlines");

        // The file becomes usable again; once the pause is over it is opened again.
        std::fs::remove_file(&blocker).unwrap();
        sink.blocked_until = Some(Instant::now());
        sink.write_line_at("three", t0, wall).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "three\n");
        let said = notices();
        assert_eq!(said.len(), 2, "{said:?}");
        assert!(said[1].starts_with("bridge log is being written again"));
        assert!(said[1].contains("8 bytes"));
        assert_eq!(sink.lost_bytes, 0);
    }

    #[tokio::test]
    async fn stderr_run_drains_to_eof_when_the_file_cannot_be_written() {
        let tmp = tempfile::tempdir().unwrap();
        let blocker = tmp.path().join("blocker");
        std::fs::write(&blocker, "x").unwrap();
        let input: Vec<u8> = (0..2000)
            .flat_map(|i| format!("line {i}\n").into_bytes())
            .collect();
        let res = StderrSink::new(blocker.join("b.log"), Redactor::default())
            .run(input.as_slice())
            .await;
        assert!(res.is_err(), "the first error is still returned");
    }

    #[test]
    fn stderr_two_sinks_same_path_same_day_share_daily_cap() {
        // BR-02: day_bytes lives only in memory per StderrSink, so a second
        // sink on the same log path (e.g. after a bridge restart the same
        // UTC day) starts with a fresh budget instead of seeing what the
        // first sink already wrote to the file. Together they blow past the
        // 10 MB/day cap the protocol promises per bridge.
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("b.log");
        let redactor = Redactor::default();
        // Same UTC day for both sinks (day = secs_since_epoch / 86_400, the
        // definition `append` already uses). We use `SystemTime::now()` so the
        // file's actual filesystem modification time lands in the same UTC day.
        let wall = SystemTime::now();
        let line = "q".repeat(MAX_LINE - 1);
        let t0 = Instant::now();
        // 152 fake seconds * 64 KiB/s ~= 9.96 MB: just under the cap on its
        // own, so neither sink trips its own `day_capped` notice.
        const SECS: u64 = 152;

        let mut sink1 = StderrSink::new(path.clone(), redactor.clone());
        for sec in 0..SECS {
            for _ in 0..8 {
                sink1
                    .write_line_at(&line, t0 + Duration::from_secs(sec), wall)
                    .unwrap();
            }
        }
        sink1.finish().unwrap();

        let mut sink2 = StderrSink::new(path.clone(), redactor);
        for sec in 0..SECS {
            for _ in 0..8 {
                sink2
                    .write_line_at(&line, t0 + Duration::from_secs(sec), wall)
                    .unwrap();
            }
        }
        sink2.finish().unwrap();

        let size = std::fs::metadata(&path).unwrap().len();
        assert!(size <= DAILY_CAP + 100, "{size}");
    }

    /// A log file with `text`, last modified `days_ago` UTC days before `now`.
    fn write_log(path: &std::path::Path, text: &str, now: SystemTime, days_ago: u64) {
        std::fs::write(path, text).unwrap();
        File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(now - Duration::from_secs(86_400 * days_ago))
            .unwrap();
    }

    fn rotated(path: &std::path::Path) -> PathBuf {
        let mut name = path.to_path_buf().into_os_string();
        name.push(".1");
        PathBuf::from(name)
    }

    #[test]
    fn stderr_file_from_an_earlier_day_is_rotated_and_new_lines_start_a_fresh_file() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("b.log");
        let now = SystemTime::now();
        write_log(&path, "old line\n", now, 3);
        let mut sink = StderrSink::new(path.clone(), Redactor::default());
        sink.write_line_at("new line", Instant::now(), now).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "new line\n");
        assert_eq!(
            std::fs::read_to_string(rotated(&path)).unwrap(),
            "old line\n"
        );
    }

    #[test]
    fn stderr_oversized_file_from_today_is_rotated() {
        // An older release let the file grow across days; its mtime is today.
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("b.log");
        let now = SystemTime::now();
        let big = "x".repeat(DAILY_CAP as usize + 1);
        write_log(&path, &big, now, 0);
        let mut sink = StderrSink::new(path.clone(), Redactor::default());
        sink.write_line_at("fresh", Instant::now(), now).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "fresh\n");
        assert_eq!(
            std::fs::metadata(rotated(&path)).unwrap().len(),
            DAILY_CAP + 1
        );
    }

    #[test]
    fn stderr_small_file_from_today_is_appended_not_rotated() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("b.log");
        let now = SystemTime::now();
        write_log(&path, "earlier today\n", now, 0);
        let mut sink = StderrSink::new(path.clone(), Redactor::default());
        sink.write_line_at("later", Instant::now(), now).unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "earlier today\nlater\n"
        );
        assert!(!rotated(&path).exists());
    }

    #[test]
    fn stderr_rotation_replaces_an_existing_old_file() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("b.log");
        let now = SystemTime::now();
        std::fs::write(rotated(&path), "two days before\n").unwrap();
        write_log(&path, "yesterday\n", now, 1);
        let mut sink = StderrSink::new(path.clone(), Redactor::default());
        sink.write_line_at("today", Instant::now(), now).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "today\n");
        assert_eq!(
            std::fs::read_to_string(rotated(&path)).unwrap(),
            "yesterday\n"
        );
        let names = std::fs::read_dir(tmp.path()).unwrap().count();
        assert_eq!(names, 2, "only the log and one old file");
    }

    #[test]
    fn stderr_day_rollover_while_running_rotates() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("b.log");
        let t0 = Instant::now();
        let wall = UNIX_EPOCH + Duration::from_secs(86_400 * 20_000 + 100);
        let mut sink = StderrSink::new(path.clone(), Redactor::default());
        sink.write_line_at("day one", t0, wall).unwrap();
        sink.write_line_at("day one again", t0, wall).unwrap();
        let next = wall + Duration::from_secs(86_400);
        sink.write_line_at("day two", t0 + Duration::from_secs(2), next)
            .unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "day two\n");
        assert_eq!(
            std::fs::read_to_string(rotated(&path)).unwrap(),
            "day one\nday one again\n"
        );
    }

    #[test]
    fn stderr_failed_rotation_does_not_stop_logging() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("b.log");
        let now = SystemTime::now();
        write_log(&path, "old line\n", now, 2);
        // A non-empty directory under the old name makes the rename fail on every platform.
        std::fs::create_dir(rotated(&path)).unwrap();
        std::fs::write(rotated(&path).join("keep"), "x").unwrap();
        let mut sink = StderrSink::new(path.clone(), Redactor::default());
        sink.write_line_at("still logging", Instant::now(), now)
            .unwrap();
        sink.write_line_at("and again", Instant::now(), now)
            .unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.starts_with("old line\n"), "{text}");
        assert!(text.contains("could not rotate the old log"), "{text}");
        assert!(text.ends_with("still logging\nand again\n"), "{text}");
        assert_eq!(text.matches("could not rotate").count(), 1);
    }

    #[test]
    fn stderr_cap_notice_after_a_rotation_stays_within_the_day() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("b.log");
        let now = SystemTime::now();
        write_log(&path, "old line\n", now, 1);
        let mut sink = StderrSink::new(path.clone(), Redactor::default());
        let t0 = Instant::now();
        let line = "q".repeat(MAX_LINE - 1);
        for sec in 0..200u64 {
            for _ in 0..8 {
                sink.write_line_at(&line, t0 + Duration::from_secs(sec), now)
                    .unwrap();
            }
        }
        let size = std::fs::metadata(&path).unwrap().len();
        assert!(size <= DAILY_CAP, "{size}");
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text.matches("daily stderr limit reached").count(), 1);
        // A new sink the same day keeps counting from this file: nothing is rotated.
        let mut again = StderrSink::new(path.clone(), Redactor::default());
        again.write_line_at("late", Instant::now(), now).unwrap();
        assert!(std::fs::read_to_string(&path).unwrap().ends_with("late\n"));
        assert_eq!(
            std::fs::read_to_string(rotated(&path)).unwrap(),
            "old line\n"
        );
    }

    #[test]
    fn stderr_redactor_masks_secret_key_inside_escaped_json_string() {
        // BR-05: mask_secret_fields only looks for the literal `"secret"`
        // key, so a `secret` field nested inside a JSON string (its quotes
        // escaped as `\"`, the common shape when `tracing` logs a request
        // body as a string) is not masked.
        let r = Redactor::default();
        let redacted = r.redact(r#"{"msg":"sending {\"secret\":\"FAKE-SENTINEL-PW\"}"}"#);
        assert!(!redacted.contains("FAKE-SENTINEL-PW"), "{redacted}");
        assert_eq!(redacted, r#"{"msg":"sending {\"secret\":\"[REDACTED]\"}"}"#);
        // An inner escaped quote does not end the masked value early.
        let redacted = r.redact(r#"{"msg":"{\"secret\":\"FAKE-\\\"PW\",\"n\":1}"}"#);
        assert_eq!(redacted, r#"{"msg":"{\"secret\":\"[REDACTED]\",\"n\":1}"}"#);
    }

    #[tokio::test]
    async fn stderr_run_reads_lines_until_eof() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("b.log");
        let r = Redactor::default();
        r.add_secret(&"FAKE-CODE-123".into());
        let input: &[u8] = b"one\r\ntwo FAKE-CODE-123\nlast";
        StderrSink::new(path.clone(), r).run(input).await.unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "one\ntwo [REDACTED]\nlast\n"
        );
    }

    /// Runs `input` through a sink that knows `secret` and returns the log text.
    async fn run_with_secret(input: &[u8], secret: &str, reader_capacity: usize) -> String {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("b.log");
        let r = Redactor::default();
        r.add_secret(&secret.into());
        let reader = tokio::io::BufReader::with_capacity(reader_capacity, input);
        StderrSink::new(path.clone(), r).run(reader).await.unwrap();
        std::fs::read_to_string(&path).unwrap()
    }

    #[tokio::test]
    async fn stderr_secret_straddling_the_read_cap_leaks_no_fragment() {
        // 100-byte fake secret repeated: 64 KiB is not a multiple of 100, so the read cap
        // lands inside a copy. Each copy shrinks to the 10-byte mask, so the logged line
        // (cut at MAX_LINE after redaction) still reaches the point where the read was cut.
        let secret = format!("FAKE-SECRET-{}", "x7Qz".repeat(22));
        assert_eq!(secret.len(), 100);
        assert_ne!(READ_LINE_CAP % secret.len(), 0);
        let mut input = secret
            .repeat(READ_LINE_CAP / secret.len() + 50)
            .into_bytes();
        input.push(b'\n');
        let text = run_with_secret(&input, &secret, 8 * 1024).await;
        assert!(text.contains("[REDACTED]"), "mask expected");
        assert!(!text.contains("FAKE"), "secret fragment leaked at the cut");
    }

    #[tokio::test]
    async fn stderr_secret_straddling_the_read_cap_without_newline_leaks_no_fragment() {
        // Same, for a last line that ends at EOF and for a reader that yields tiny chunks.
        let secret = format!("FAKE-SECRET-{}", "x7Qz".repeat(22));
        let input = secret
            .repeat(READ_LINE_CAP / secret.len() + 50)
            .into_bytes();
        let text = run_with_secret(&input, &secret, 7).await;
        assert!(text.contains("[REDACTED]"), "mask expected");
        assert!(!text.contains("FAKE"), "secret fragment leaked at the cut");
    }

    #[tokio::test]
    async fn stderr_endless_line_stays_bounded_and_leaks_nothing() {
        // 4 MiB with no newline: only READ_LINE_CAP is ever held, and no fragment is logged.
        let secret = format!("FAKE-SECRET-{}", "x7Qz".repeat(22));
        let input = secret.repeat(4 * 1024 * 1024 / secret.len()).into_bytes();
        let text = run_with_secret(&input, &secret, 8 * 1024).await;
        assert!(!text.contains("FAKE"), "secret fragment leaked at the cut");
        assert!(text.len() <= MAX_LINE + 1, "{}", text.len());
    }

    #[tokio::test(flavor = "current_thread")]
    async fn stderr_file_writes_run_off_the_async_executor() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("b.log");
        let input: &[u8] = b"one
two
";
        StderrSink::new(path.clone(), Redactor::default())
            .run(input)
            .await
            .unwrap();
        // The executor thread made no file write; the lines still reached the file.
        assert_eq!(WRITES_HERE.with(std::cell::Cell::get), 0);
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "one
two
"
        );
    }
}
