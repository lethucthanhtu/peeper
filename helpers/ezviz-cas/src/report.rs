//! The redacted result file of the owner-run test. Only codes, modes, counts and codec names
//! are recorded; free text is scrubbed against every secret of the run, and the final JSON is
//! checked once more before it is written.

use std::path::Path;

use serde_json::{Map, Value, json};

use crate::redact::{Secret, scrub};

#[derive(Debug, Default)]
pub struct Report {
    /// Step name → result code (EZVIZ `resultCode`/`meta.code`, CAS error number, ...).
    pub steps: Vec<(String, String)>,
    pub connection_mode: Option<String>,
    pub bytes_raw: u64,
    pub bytes_video: u64,
    pub bytes_audio: u64,
    pub codec: Option<String>,
    pub audio_codec: Option<String>,
    pub aus: u64,
    pub keyframes: u64,
    pub duration_ms: u64,
    pub first_au_ms: Option<u64>,
    pub encrypted: Option<bool>,
    pub notes: Vec<String>,
}

impl Report {
    pub fn step(&mut self, name: &str, code: impl ToString) {
        self.steps.push((name.to_owned(), code.to_string()));
    }

    pub fn note(&mut self, text: impl Into<String>) {
        self.notes.push(text.into());
    }

    /// JSON with every string scrubbed against `secrets`.
    pub fn to_json(&self, secrets: &[&Secret]) -> String {
        let s = |t: &str| Value::String(scrub(t, secrets));
        let mut steps = Map::new();
        for (k, v) in &self.steps {
            steps.insert(scrub(k, secrets), s(v));
        }
        let v = json!({
            "schema": "ezviz-cas-owner-test/1",
            "steps": steps,
            "connectionMode": self.connection_mode.as_deref().map(s),
            "bytes": { "raw": self.bytes_raw, "video": self.bytes_video, "audio": self.bytes_audio },
            "codec": self.codec.as_deref().map(s),
            "audioCodec": self.audio_codec.as_deref().map(s),
            "accessUnits": self.aus,
            "keyframes": self.keyframes,
            "durationMs": self.duration_ms,
            "firstAuMs": self.first_au_ms,
            "encrypted": self.encrypted,
            "notes": self.notes.iter().map(|n| s(n)).collect::<Vec<_>>(),
        });
        serde_json::to_string_pretty(&v).unwrap_or_default()
    }

    /// Writes the report; refuses if any secret (of 4+ chars) still appears in the output.
    pub fn write(&self, path: &Path, secrets: &[&Secret]) -> std::io::Result<()> {
        let text = self.to_json(secrets);
        if leaks(&text, secrets) {
            return Err(std::io::Error::other(
                "report still contains a secret; not written",
            ));
        }
        std::fs::write(path, text)
    }
}

/// True when a non-trivial secret occurs in `text`.
pub fn leaks(text: &str, secrets: &[&Secret]) -> bool {
    secrets
        .iter()
        .any(|s| s.expose().len() >= 4 && text.contains(s.expose()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_never_contains_secrets() {
        let pw = Secret::new("P@ssw0rd-owner");
        let tok = Secret::new("at.abcdefghijklmnop");
        let mut r = Report::default();
        r.step("login", "200");
        r.note("server said bad token at.abcdefghijklmnop for P@ssw0rd-owner".to_string());
        r.codec = Some("h264".into());
        r.aus = 250;
        let j = r.to_json(&[&pw, &tok]);
        assert!(!leaks(&j, &[&pw, &tok]), "{j}");
        assert!(j.contains("\"accessUnits\": 250"));
        assert!(j.contains("<redacted>"));
        let dir = std::env::temp_dir().join(format!("ezviz-cas-report-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("r.json");
        r.write(&p, &[&pw, &tok]).unwrap();
        let back = std::fs::read_to_string(&p).unwrap();
        assert!(!back.contains("P@ssw0rd") && !back.contains("abcdefghijklmnop"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn leak_check_ignores_tiny_values() {
        assert!(!leaks("code 12", &[&Secret::new("12")]));
        assert!(leaks("x ABCD y", &[&Secret::new("ABCD")]));
    }
}
