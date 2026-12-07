//! Host error types: bridge JSON-RPC errors mapped to `camdeck_core::Error`
//! (arch §7.1, bp §10).

use std::time::Duration;

use camdeck_core::caps::CapabilityKind;
use camdeck_core::error::Error;
use serde_json::Value;

use crate::proto::codes;
use crate::proto::message::RpcError;

/// Used when a `RateLimited` error carries no usable `retryAfterMs`.
const DEFAULT_RETRY_AFTER: Duration = Duration::from_secs(1);

/// Longest bridge error message kept; the rest is dropped.
const MAX_MESSAGE: usize = 200;
/// Longest vendor error code kept.
const MAX_CODE: usize = 64;

/// Alphanumeric runs this long are treated as tokens, even when they are letters only.
const LONG_TOKEN: usize = 12;

/// Bridge error text is untrusted and ends up in logs and the UI: control and bidi characters
/// are dropped, words that look like a URL, a `key=value` pair, an address, a path or a long
/// token are replaced and the text is capped.
fn log_safe(text: &str, max: usize) -> String {
    // Dropped before the words are judged, so a hidden character cannot split a secret.
    let clean: String = text.chars().filter(|&c| !is_dropped(c)).collect();
    clean
        .split_whitespace()
        .map(|w| if sensitive(w) { "[…]" } else { w })
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(max)
        .collect()
}

/// Control characters other than whitespace, and characters that show nothing or reorder text:
/// zero-width characters, bidi marks, embeddings, overrides and isolates, invisible operators,
/// the soft hyphen and the BOM.
fn is_dropped(c: char) -> bool {
    (c.is_control() && !c.is_whitespace())
        || matches!(
            c,
            '\u{00AD}'
                | '\u{061C}'
                | '\u{200B}'..='\u{200F}'
                | '\u{202A}'..='\u{202E}'
                | '\u{2060}'..='\u{206F}'
                | '\u{FEFF}'
        )
}

fn sensitive(word: &str) -> bool {
    let digits = word.chars().filter(char::is_ascii_digit).count();
    let letters = word.chars().filter(|c| c.is_alphabetic()).count();
    word.contains("://")
        || word.contains(['@', '\\', '='])
        || (word.matches('.').count() >= 3 && digits >= 4)
        || word.matches(':').count() >= 2
        || (digits > 0 && letters > 0 && digits + letters >= 8)
        || word
            .split(|c: char| !c.is_alphanumeric())
            .any(|run| run.chars().count() >= LONG_TOKEN)
}

/// Maps a bridge error reply for `method` to the cross-seam error (arch §7.1 table).
///
/// −32601 is never a protocol violation: the bridge simply lacks the capability that the
/// method belongs to.
pub fn map_rpc_error(e: &RpcError, method: &str) -> Error {
    let data = e.data.as_ref();
    let field = |name: &str| data.and_then(|d| d.get(name));
    match e.code {
        codes::METHOD_NOT_FOUND => Error::NotSupported {
            capability: capability_of_method(method),
        },
        codes::NOT_SUPPORTED => Error::NotSupported {
            capability: field("capability")
                .and_then(Value::as_str)
                .and_then(capability_from_name)
                .unwrap_or_else(|| capability_of_method(method)),
        },
        codes::AUTH => Error::Auth {
            user_action: field("userAction").is_some_and(|v| !v.is_null()),
        },
        // The bridge's own device id is not a core `DeviceId`; the caller knows which
        // device it asked about.
        codes::OFFLINE => Error::Offline { device: None },
        codes::TIMEOUT => Error::Timeout,
        codes::RATE_LIMITED => Error::RateLimited {
            retry_after: field("retryAfterMs")
                .and_then(Value::as_u64)
                .map(Duration::from_millis)
                .unwrap_or(DEFAULT_RETRY_AFTER),
        },
        codes::VENDOR => Error::Vendor {
            code: field("vendorCode")
                .map(|v| match v {
                    Value::String(s) => s.chars().take(MAX_CODE).collect(),
                    other => other.to_string().chars().take(MAX_CODE).collect(),
                })
                .unwrap_or_default(),
            message: log_safe(
                field("vendorMessage")
                    .and_then(Value::as_str)
                    .unwrap_or(&e.message),
                MAX_MESSAGE,
            ),
        },
        codes::INCOMPATIBLE => Error::Incompatible {
            supported: field("supported")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default(),
        },
        codes::PARSE_ERROR | codes::INVALID_REQUEST | codes::INVALID_PARAMS => {
            Error::Protocol(format!("{method}: {}", log_safe(&e.message, MAX_MESSAGE)))
        }
        _ => Error::Internal(format!("{method}: {}", log_safe(&e.message, MAX_MESSAGE))),
    }
}

/// The capability a method belongs to, by its namespace.
pub fn capability_of_method(method: &str) -> CapabilityKind {
    match method.split('.').next().unwrap_or("") {
        "ptz" => CapabilityKind::Ptz,
        "snapshot" => CapabilityKind::Snapshot,
        "stream" => CapabilityKind::Live,
        "playback" => CapabilityKind::Playback,
        _ => CapabilityKind::Other,
    }
}

fn capability_from_name(name: &str) -> Option<CapabilityKind> {
    Some(match name {
        "live" => CapabilityKind::Live,
        "ptz" => CapabilityKind::Ptz,
        "snapshot" => CapabilityKind::Snapshot,
        "audio" => CapabilityKind::Audio,
        "playback" => CapabilityKind::Playback,
        "discovery" => CapabilityKind::Discovery,
        "events" => CapabilityKind::Events,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn err(code: i32) -> RpcError {
        RpcError::new(code, "boom")
    }

    fn err_data(code: i32, data: Value) -> RpcError {
        RpcError {
            data: Some(data),
            ..err(code)
        }
    }

    #[test]
    fn rpc_error_mapping_table() {
        assert!(matches!(
            map_rpc_error(&err(-32601), "ptz.move"),
            Error::NotSupported {
                capability: CapabilityKind::Ptz
            }
        ));
        assert_eq!(
            map_rpc_error(&err(-32601), "snapshot.get"),
            Error::NotSupported {
                capability: CapabilityKind::Snapshot
            }
        );
        assert_eq!(
            map_rpc_error(&err(-32601), "stream.open"),
            Error::NotSupported {
                capability: CapabilityKind::Live
            }
        );
        assert_eq!(
            map_rpc_error(&err(-32601), "playback.list"),
            Error::NotSupported {
                capability: CapabilityKind::Playback
            }
        );
        assert_eq!(
            map_rpc_error(&err(-32601), "playback.open"),
            Error::NotSupported {
                capability: CapabilityKind::Playback
            }
        );
        assert_eq!(
            map_rpc_error(&err(-32601), "account.list"),
            Error::NotSupported {
                capability: CapabilityKind::Other
            }
        );
        assert_eq!(
            map_rpc_error(&err_data(-32010, json!({"capability": "audio"})), "x.y"),
            Error::NotSupported {
                capability: CapabilityKind::Audio
            }
        );
        assert_eq!(
            map_rpc_error(&err(-32010), "ptz.stop"),
            Error::NotSupported {
                capability: CapabilityKind::Ptz
            }
        );
        assert_eq!(
            map_rpc_error(
                &err_data(-32020, json!({"userAction": {"kind": "captcha"}})),
                "account.connect"
            ),
            Error::Auth { user_action: true }
        );
        assert_eq!(
            map_rpc_error(&err_data(-32020, json!({"accountId": "a1"})), "x"),
            Error::Auth { user_action: false }
        );
        assert_eq!(
            map_rpc_error(&err_data(-32030, json!({"deviceId": "d1"})), "stream.open"),
            Error::Offline { device: None }
        );
        assert_eq!(map_rpc_error(&err(-32031), "x"), Error::Timeout);
        assert_eq!(
            map_rpc_error(&err_data(-32040, json!({"retryAfterMs": 2500})), "x"),
            Error::RateLimited {
                retry_after: Duration::from_millis(2500)
            }
        );
        assert_eq!(
            map_rpc_error(&err(-32040), "x"),
            Error::RateLimited {
                retry_after: DEFAULT_RETRY_AFTER
            }
        );
        assert_eq!(
            map_rpc_error(
                &err_data(
                    -32050,
                    json!({"vendorCode": 10002, "vendorMessage": "busy"})
                ),
                "x"
            ),
            Error::Vendor {
                code: "10002".into(),
                message: "busy".into()
            }
        );
        assert_eq!(
            map_rpc_error(&err(-32050), "x"),
            Error::Vendor {
                code: String::new(),
                message: "boom".into()
            }
        );
        assert_eq!(
            map_rpc_error(
                &err_data(-32001, json!({"supported": ["2.0"]})),
                "initialize"
            ),
            Error::Incompatible {
                supported: vec!["2.0".into()]
            }
        );
        for code in [-32700, -32600, -32602] {
            assert!(matches!(map_rpc_error(&err(code), "x"), Error::Protocol(_)));
        }
        assert!(matches!(
            map_rpc_error(&err(-32099), "x"),
            Error::Internal(_)
        ));
        assert!(matches!(map_rpc_error(&err(-1), "x"), Error::Internal(_)));
    }

    fn shown(e: &Error) -> String {
        format!("{e} {e:?}")
    }

    #[test]
    fn rpc_error_text_is_redacted_and_capped() {
        let nasty = "failed token=FAKE-TOKEN-123 at https://example.invalid/x?sig=abc end";
        for code in [-32050, -32600, -32099] {
            let mut e = RpcError::new(code, nasty);
            if code == -32050 {
                e.data = Some(json!({"vendorMessage": nasty, "vendorCode": "E-1"}));
            }
            let text = shown(&map_rpc_error(&e, "stream.open"));
            assert!(!text.contains("FAKE-TOKEN-123"), "{code}: {text}");
            assert!(!text.contains("example.invalid"), "{code}: {text}");
            assert!(!text.contains("sig=abc"), "{code}: {text}");
            assert!(text.contains("failed"), "{code}: {text}");
        }
        let long = "x".repeat(10_000);
        let e = map_rpc_error(&RpcError::new(-32099, long.as_str()), "x");
        assert!(shown(&e).len() < 600, "{}", shown(&e).len());
        let e = RpcError {
            data: Some(json!({"vendorCode": long})),
            ..err(-32050)
        };
        assert!(shown(&map_rpc_error(&e, "x")).len() < 600);
    }

    #[test]
    fn log_safe_drops_control_and_bidi_characters() {
        let hostile = "oops\u{1b}[Hdone \u{202E}evil\u{2066}x\u{2069} \u{200E}a\u{200F}b \u{61C}c \u{0}\u{7}ok";
        let out = log_safe(hostile, 200);
        assert_eq!(out, "oops[Hdone evilx ab c ok");
        assert!(out.chars().all(|c| !c.is_control()), "{out:?}");
        // The same through the mapped error text, which reaches logs and the UI.
        let e = map_rpc_error(&RpcError::new(-32050, "boom\u{1b}[2J\u{202E}"), "x");
        let text = shown(&e);
        assert!(
            !text.contains('\u{1b}') && !text.contains('\u{202E}'),
            "{text}"
        );
        let e = map_rpc_error(&RpcError::new(-32099, "boom\u{1b}[2J\u{202E}"), "x");
        assert!(!shown(&e).contains('\u{202E}'));
    }

    #[test]
    fn log_safe_hides_a_control_character_inside_a_secret() {
        // A control or bidi character must not split a secret into harmless-looking pieces.
        let out = log_safe("abcd\u{200B}efgh\u{200B}ijklmn", 200);
        assert_eq!(out, "[…]");
    }

    #[test]
    fn log_safe_masks_long_letter_only_tokens_but_keeps_normal_words() {
        let token = "abcdefghijklmnop";
        assert_eq!(log_safe(&format!("bad {token} here"), 200), "bad […] here");
        assert_eq!(log_safe("abcdefghijkl", 200), "[…]");
        assert_eq!(log_safe("abcdefghijk", 200), "abcdefghijk");
        let normal = "request timed out; device unavailable, session invalid (rate limited)";
        assert_eq!(log_safe(normal, 200), normal);
        // Vietnamese words with diacritics are short and stay.
        assert_eq!(
            log_safe("L\u{1ED7}i k\u{1EBF}t n\u{1ED1}i", 200),
            "L\u{1ED7}i k\u{1EBF}t n\u{1ED1}i"
        );
    }
}
