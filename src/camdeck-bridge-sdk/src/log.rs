//! One JSON log line per event on stderr (camdeck-bridge/1 section 11).
//!
//! Never pass a secret, a session id, an API host or a feature code in `fields`; the
//! conformance check 8 fails the bridge if one shows up on stderr. Wrap secrets in
//! [`crate::Secret`], whose `Debug` and `Display` print [`crate::REDACTED`].
//!
//! Tests can divert the lines into memory with [`start_capture`] and read them back with
//! [`take_captured`]. The sink is process-global, so only one test per test binary
//! should use it.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU8, Ordering};

use serde_json::{Value, json};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

static CAPTURE: Mutex<Option<Vec<String>>> = Mutex::new(None);

/// Rank of the least severe level that is written. The core sends its level in `initialize`
/// (`logLevel`, see [`set_level`]); until then, and for a level this SDK does not know, it is
/// `info`, so the per-request `debug` lines no longer fill the bridge's daily log budget.
static MIN_RANK: AtomicU8 = AtomicU8::new(RANK_INFO);

const RANK_INFO: u8 = 2;

/// Severity of a level name (`trace` 0 up to `error` 4), or `None` for a name not known.
fn rank(level: &str) -> Option<u8> {
    match level.to_ascii_lowercase().as_str() {
        "trace" => Some(0),
        "debug" => Some(1),
        "info" => Some(RANK_INFO),
        "warn" | "warning" => Some(3),
        "error" => Some(4),
        _ => None,
    }
}

/// Whether a line of `level` is written when lines below `min` are dropped. A level this SDK
/// does not know is always written, so a typo never hides a line.
fn passes(level: &str, min: u8) -> bool {
    rank(level).is_none_or(|r| r >= min)
}

/// Sets the least severe level that is written, from the `logLevel` the core sent in
/// `initialize`. A name that is not `trace`, `debug`, `info`, `warn` or `error` changes
/// nothing. Returns whether the name was understood.
pub fn set_level(level: &str) -> bool {
    match rank(level) {
        Some(r) => {
            MIN_RANK.store(r, Ordering::Relaxed);
            true
        }
        None => false,
    }
}

/// The current time as RFC 3339 (UTC).
pub fn now_rfc3339() -> String {
    // A UTC time always formats; the fallback only keeps this free of a panic path.
    OffsetDateTime::now_utc()
        .format(&Rfc3339)
        .unwrap_or_else(|_| String::from("1970-01-01T00:00:00Z"))
}

/// The rank behind the level now in force, for tests of the code that sets it.
#[cfg(test)]
pub(crate) fn current_rank() -> u8 {
    MIN_RANK.load(Ordering::Relaxed)
}

/// Writes one log line: `{"ts","level","msg","fields"}`. Lines below the level the core asked
/// for in `initialize` (default `info`) are dropped.
pub fn log(level: &str, msg: &str, fields: Value) {
    let mut sink = CAPTURE.lock().unwrap_or_else(|e| e.into_inner());
    // A capturing test sees every level; the level only applies to what reaches stderr.
    if sink.is_none() && !passes(level, MIN_RANK.load(Ordering::Relaxed)) {
        return;
    }
    let line =
        json!({"ts": now_rfc3339(), "level": level, "msg": msg, "fields": fields}).to_string();
    match sink.as_mut() {
        Some(buf) => buf.push(line),
        None => eprintln!("{line}"),
    }
}

/// Starts keeping log lines in memory instead of printing them. Every level is kept, so a
/// test sees the `debug` lines the default level would drop.
pub fn start_capture() {
    *CAPTURE.lock().unwrap_or_else(|e| e.into_inner()) = Some(Vec::new());
}

/// Returns the lines kept since [`start_capture`] and clears the buffer. Capturing
/// continues.
pub fn take_captured() -> Vec<String> {
    CAPTURE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_mut()
        .map(std::mem::take)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamp_is_rfc3339() {
        let t = now_rfc3339();
        assert!(OffsetDateTime::parse(&t, &Rfc3339).is_ok(), "{t}");
    }

    #[test]
    fn levels_are_ranked_and_unknown_ones_always_pass() {
        assert_eq!(rank("DEBUG"), Some(1));
        assert_eq!(rank("warning"), rank("warn"));
        assert_eq!(rank("loud"), None);
        // Default `info`: debug is dropped, info and above are written.
        assert!(!passes("debug", RANK_INFO));
        assert!(!passes("trace", RANK_INFO));
        assert!(passes("info", RANK_INFO));
        assert!(passes("warn", RANK_INFO));
        assert!(passes("error", RANK_INFO));
        // `warn` hides info; `debug` shows everything but trace.
        assert!(!passes("info", 3));
        assert!(passes("error", 3));
        assert!(passes("debug", 1));
        assert!(!passes("trace", 1));
        assert!(passes("loud", 4), "a level not known is never hidden");
    }

    #[test]
    fn an_unknown_level_name_is_not_applied() {
        assert!(!set_level("verbose"));
        assert!(!set_level(""));
    }

    #[test]
    fn capture_keeps_lines_in_order() {
        start_capture();
        log("info", "first", json!({"a": 1}));
        log("warn", "second", json!({}));
        // The default level (`info`) drops this line on stderr, but a capture keeps it.
        log("debug", "third", json!({}));
        // Other unit tests in this binary may log too, so look only at our own lines.
        let lines: Vec<Value> = take_captured()
            .iter()
            .map(|l| serde_json::from_str::<Value>(l).unwrap())
            .filter(|v| v["msg"] == "first" || v["msg"] == "second" || v["msg"] == "third")
            .collect();
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[2]["level"], "debug");
        assert_eq!(lines[0]["msg"], "first");
        assert_eq!(lines[0]["level"], "info");
        assert_eq!(lines[0]["fields"]["a"], 1);
        assert_eq!(lines[1]["msg"], "second");
    }
}
