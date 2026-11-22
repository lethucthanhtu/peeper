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
/// Bytes of one line kept in memory while reading; longer lines are discarded beyond this.
const READ_LINE_CAP: usize = 64 * 1024;

const MASK: &str = "[REDACTED]";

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
fn mask_secret_fields(line: &str) -> String {
    const KEY: &str = "\"secret\"";
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(pos) = rest.find(KEY) {
        let after_key = pos + KEY.len();
        out.push_str(&rest[..after_key]);
        rest = &rest[after_key..];
        let trimmed = rest.trim_start();
        let Some(after_colon) = trimmed.strip_prefix(':') else {
            continue;
        };
        let value = after_colon.trim_start();
        let Some(body) = value.strip_prefix('"') else {
            continue;
        };
        // Copy the separator verbatim, then skip the string body up to its closing quote.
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
            // Unterminated: mask everything up to the end of the line.
            None => rest = "",
        }
    }
    out.push_str(rest);
    out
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
        }
    }

    /// Copies `r` line by line until EOF, then writes any pending drop marker.
    pub async fn run<R: AsyncBufRead + Unpin>(mut self, mut r: R) -> io::Result<()> {
        let mut line = Vec::new();
        let mut overflow = false;
        loop {
            let buf = r.fill_buf().await?;
            if buf.is_empty() {
                if !line.is_empty() {
                    self.write_bytes(&line)?;
                }
                return self.finish();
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
                }
                self.write_bytes(&line)?;
                line.clear();
                overflow = false;
            }
        }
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
        let day = wall
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() / 86_400);
        if day != self.day {
            self.day = day;
            self.day_bytes = 0;
            self.day_capped = false;
        }
        if self.day_capped {
            return Ok(());
        }
        if self.day_bytes + text.len() as u64 > DAILY_CAP {
            self.day_capped = true;
            return self.raw_write("[… daily stderr limit reached]\n");
        }
        self.day_bytes += text.len() as u64;
        self.raw_write(text)
    }

    fn raw_write(&mut self, text: &str) -> io::Result<()> {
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
        match self.file.as_mut() {
            Some(f) => f.write_all(text.as_bytes()),
            None => Ok(()),
        }
    }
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
}
