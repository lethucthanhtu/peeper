//! Forwards what the helper says about a stream's audio (`helpers/ezviz-cas/src/audio_log.rs`)
//! to the bridge log.
//!
//! Only the exact forms below pass, and the text is built again from the parsed parts, so
//! nothing but fixed words, codec numbers and counts can reach the log.

use serde_json::json;

use super::{log_stage, stage_of};
use crate::log::log;

/// Logs a helper stderr line if it is a stage timing or an audio line; ignores any other.
pub(super) fn log_helper_line(line: &str) {
    if let Some((stage, ms)) = stage_of(line) {
        log_stage(stage, ms);
    } else if let Some(text) = parse(line) {
        log("info", &text, json!({}));
    }
}

/// The text to log for a helper audio line; `None` for any other line.
pub(super) fn parse(line: &str) -> Option<String> {
    let rest = line.trim_end().strip_prefix("[ezviz-cas] audio ")?;
    let text = if let Some(rest) = rest.strip_prefix("container ") {
        let (name, imkh) = rest.split_once(", ")?;
        let name = known(name, &["ps", "rtp"])?;
        match imkh.strip_prefix("imkh ") {
            Some(id) => format!("container {name}, imkh 0x{:04x}", hex(id, 4)?),
            None => format!("container {name}, {}", known(imkh, &["no imkh"])?),
        }
    } else if let Some(rest) = rest.strip_prefix("codec ") {
        let (name, wire_type) = rest.split_once(", ")?;
        let name = known(name, &["aac", "mulaw", "alaw", "unknown"])?;
        match wire_type.strip_prefix("type ") {
            Some(t) => format!("codec {name}, type 0x{:02x}", hex(t, 2)?),
            None => format!("codec {name}, {}", known(wire_type, &["no type"])?),
        }
    } else if let Some(rest) = rest.strip_prefix("sent ") {
        format!("sent {} in total", number(rest.strip_suffix(" in total")?)?)
    } else if let Some(rest) = rest.strip_prefix("dropped: ") {
        format!("dropped: {}", reason(rest)?)
    } else {
        let (count, rest) = rest.strip_prefix("dropped ")?.split_once(" in total: ")?;
        format!("dropped {} in total: {}", number(count)?, reason(rest)?)
    };
    Some(format!("audio {text}"))
}

fn reason(s: &str) -> Option<String> {
    if let Some(id) = s.strip_prefix("unknown codec ") {
        return Some(format!("unknown codec 0x{:04x}", hex(id, 4)?));
    }
    if let Some(t) = s.strip_prefix("unknown stream type ") {
        return Some(format!("unknown stream type 0x{:02x}", hex(t, 2)?));
    }
    if let Some(rest) = s.strip_prefix("rtp payload type ") {
        let pt = number(rest.strip_suffix(" (may not be audio)")?).filter(|n| *n < 128)?;
        return Some(format!("rtp payload type {pt} (may not be audio)"));
    }
    known(
        s,
        &[
            "private stream 0xbd (may not be audio)",
            "aac before encryption is known",
            "aac encrypted, no key",
            "aac encrypted, wrong key",
            "before first keyframe",
        ],
    )
    .map(str::to_string)
}

fn known(s: &str, words: &[&'static str]) -> Option<&'static str> {
    words.iter().find(|w| **w == s).copied()
}

/// `0x` and exactly `digits` hex digits.
fn hex(s: &str, digits: usize) -> Option<u16> {
    let s = s.strip_prefix("0x")?;
    if s.len() != digits || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u16::from_str_radix(s, 16).ok()
}

fn number(s: &str) -> Option<u64> {
    if !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every form the helper prints; its own tests check that the list is complete.
    const LINES: &str = include_str!("../../../../helpers/ezviz-cas/src/audio_log/lines.txt");

    #[test]
    fn helper_audio_lines_are_forwarded_unchanged() {
        for l in LINES.lines() {
            assert_eq!(parse(&format!("[ezviz-cas] {l}\r\n")).as_deref(), Some(l));
        }
    }

    #[test]
    fn anything_else_is_not_forwarded() {
        for l in LINES.lines() {
            for extra in [" C12345678", " https://host.example/x", " extra"] {
                assert_eq!(parse(&format!("[ezviz-cas] {l}{extra}")), None, "{l}");
            }
            assert_eq!(parse(l), None, "no prefix: {l}");
        }
        for l in [
            "",
            "container C12345678, no imkh",
            "container ps, imkh C12345678",
            "container ps, imkh 0x12345678",
            "container ps, imkh 0x+123",
            "codec alaw, type 0x090",
            "codec https://host.example/x, no type",
            "codec alaw, C12345678",
            "sent C12345678 in total",
            "sent  in total",
            "sent -1 in total",
            "sent 99999999999999999999999 in total",
            "dropped: C12345678",
            "dropped: unknown stream type 0x096",
            "dropped: rtp payload type 104",
            "dropped: rtp payload type 200 (may not be audio)",
            "dropped: the camera at https://host.example/x",
            "dropped x in total: before first keyframe",
            "dropped 5 in total: token=abc",
        ] {
            assert_eq!(parse(&format!("[ezviz-cas] audio {l}")), None, "{l}");
        }
    }

    #[test]
    fn audio_lines_reach_the_log_at_info() {
        crate::log::start_capture();
        log_helper_line("[ezviz-cas] audio dropped: unknown codec 0x7a5b");
        log_helper_line("[ezviz-cas] audio dropped: serial C12345678");
        // The sink is process-wide: other tests may log too, so look at these lines only.
        let logs: Vec<String> = crate::log::take_captured()
            .into_iter()
            .filter(|l| l.contains("audio dropped"))
            .collect();
        assert!(
            logs.iter()
                .any(|l| l.contains("0x7a5b") && l.contains(r#""info""#)),
            "{logs:?}"
        );
        assert!(!logs.iter().any(|l| l.contains("C12345678")), "{logs:?}");
    }
}
