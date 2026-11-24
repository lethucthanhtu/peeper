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

use serde_json::{Value, json};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

static CAPTURE: Mutex<Option<Vec<String>>> = Mutex::new(None);

/// The current time as RFC 3339 (UTC).
pub fn now_rfc3339() -> String {
    // A UTC time always formats; the fallback only keeps this free of a panic path.
    OffsetDateTime::now_utc()
        .format(&Rfc3339)
        .unwrap_or_else(|_| String::from("1970-01-01T00:00:00Z"))
}

/// Writes one log line: `{"ts","level","msg","fields"}`.
pub fn log(level: &str, msg: &str, fields: Value) {
    let line =
        json!({"ts": now_rfc3339(), "level": level, "msg": msg, "fields": fields}).to_string();
    let mut sink = CAPTURE.lock().unwrap_or_else(|e| e.into_inner());
    match sink.as_mut() {
        Some(buf) => buf.push(line),
        None => eprintln!("{line}"),
    }
}

/// Starts keeping log lines in memory instead of printing them.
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
    fn capture_keeps_lines_in_order() {
        start_capture();
        log("info", "first", json!({"a": 1}));
        log("warn", "second", json!({}));
        // Other unit tests in this binary may log too, so look only at our own lines.
        let lines: Vec<Value> = take_captured()
            .iter()
            .map(|l| serde_json::from_str::<Value>(l).unwrap())
            .filter(|v| v["msg"] == "first" || v["msg"] == "second")
            .collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0]["msg"], "first");
        assert_eq!(lines[0]["level"], "info");
        assert_eq!(lines[0]["fields"]["a"], 1);
        assert_eq!(lines[1]["msg"], "second");
    }
}
