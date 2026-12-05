//! `EngineError`: the error type returned across the UniFFI boundary. Variants are codes, not
//! sentences — the shell's own catalogue supplies user-facing text. `detail` is a diagnostic
//! string, already scrubbed of secrets (see [`scrub_detail`]).

use camdeck_core::caps::DeviceInfo;
use camdeck_core::redact::redact_url;

/// Diagnostics shown nowhere but a developer log; always scrubbed before it reaches here.
#[derive(uniffi::Error, thiserror::Error, Debug, Clone, PartialEq, Eq)]
pub enum EngineError {
    #[error("invalid input: {field}")]
    InvalidInput { field: String },
    #[error("not found")]
    NotFound,
    #[error("auth failed")]
    AuthFailed,
    #[error("unreachable")]
    Unreachable,
    #[error("unsupported")]
    Unsupported,
    #[error("internal: {detail}")]
    Internal { detail: String },
}

impl EngineError {
    pub fn internal(detail: impl Into<String>) -> Self {
        EngineError::Internal {
            detail: scrub_detail(&detail.into()),
        }
    }
}

/// Rejection of a field the user (or the shell) filled in wrongly.
pub(crate) fn invalid(field: &str) -> EngineError {
    EngineError::InvalidInput {
        field: field.to_owned(),
    }
}

/// What a call answers once the engine has shut down.
pub(crate) fn closed_error() -> EngineError {
    EngineError::internal("engine is shut down")
}

/// "Manufacturer model" when the device told us. Never a serial or IP.
pub(crate) fn model_text(info: &DeviceInfo) -> Option<String> {
    let clean = |s: &Option<String>| {
        s.as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    match (clean(&info.manufacturer), clean(&info.model)) {
        (Some(maker), Some(model)) if model.starts_with(&maker) => Some(model),
        (Some(maker), Some(model)) => Some(format!("{maker} {model}")),
        (Some(one), None) | (None, Some(one)) => Some(one),
        (None, None) => None,
    }
}

/// Caps the length and redacts anything URL-shaped so a stray secret never leaves the engine.
pub fn scrub_detail(detail: &str) -> String {
    const MAX_LEN: usize = 256;
    let scrubbed = redact_tokens(detail);
    if scrubbed.chars().count() > MAX_LEN {
        let truncated: String = scrubbed.chars().take(MAX_LEN).collect();
        format!("{truncated}…")
    } else {
        scrubbed
    }
}

/// Finds URL-like tokens (containing "://") in free text and redacts each one with
/// [`redact_url`], leaving the surrounding text untouched.
fn redact_tokens(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for word in text.split_inclusive(char::is_whitespace) {
        let trimmed_end = word.trim_end();
        let suffix = &word[trimmed_end.len()..];
        if trimmed_end.contains("://") {
            if let Ok(url) = url::Url::parse(trimmed_end) {
                out.push_str(&redact_url(&url));
            } else {
                // Unparsable but URL-shaped: drop it rather than risk leaking userinfo.
                out.push_str("[url]");
            }
        } else {
            out.push_str(trimmed_end);
        }
        out.push_str(suffix);
    }
    out
}

/// Maps a `camdeck_core::error::Error` (from camdeck-lan/camdeck-core) to the engine's public error.
impl From<camdeck_core::error::Error> for EngineError {
    fn from(err: camdeck_core::error::Error) -> Self {
        use camdeck_core::error::Error as E;
        match err {
            E::Auth { .. } => EngineError::AuthFailed,
            E::Offline { .. } | E::Timeout => EngineError::Unreachable,
            E::NotSupported { .. } => EngineError::Unsupported,
            other => EngineError::internal(other.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrub_detail_truncates_long_text() {
        let long = "x".repeat(400);
        let scrubbed = scrub_detail(&long);
        assert!(scrubbed.chars().count() <= 257);
        assert!(scrubbed.ends_with('…'));
    }

    #[test]
    fn scrub_detail_redacts_urls() {
        let text = "failed GET http://user:pass@host.example/path?token=secret123 (timeout)";
        let scrubbed = scrub_detail(text);
        assert!(!scrubbed.contains("pass"));
        assert!(!scrubbed.contains("secret123"));
    }

    #[test]
    fn scrub_detail_leaves_plain_text_alone() {
        let text = "connection refused";
        assert_eq!(scrub_detail(text), text);
    }

    #[test]
    fn maps_core_errors() {
        use camdeck_core::error::Error as E;
        assert_eq!(
            EngineError::from(E::Auth { user_action: true }),
            EngineError::AuthFailed
        );
        assert_eq!(
            EngineError::from(E::Offline { device: None }),
            EngineError::Unreachable
        );
        assert_eq!(EngineError::from(E::Timeout), EngineError::Unreachable);
        assert_eq!(
            EngineError::from(E::NotSupported {
                capability: camdeck_core::caps::CapabilityKind::Ptz
            }),
            EngineError::Unsupported
        );
        assert!(matches!(
            EngineError::from(E::Protocol("bad".into())),
            EngineError::Internal { .. }
        ));
    }
}
