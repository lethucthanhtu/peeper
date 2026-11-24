//! Owner: T2. Core error types.

use std::time::Duration;

use crate::caps::CapabilityKind;
use crate::ids::DeviceId;

/// The cross-seam error (arch section 7.1). `Display` is secret-free by construction:
/// variants carry ids and short English texts, never URLs or secret values.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("capability not supported: {capability:?}")]
    NotSupported { capability: CapabilityKind },
    #[error("authentication required (user action: {user_action})")]
    Auth { user_action: bool },
    #[error("device offline{}", device.as_ref().map(|d| format!(": {d}")).unwrap_or_default())]
    Offline { device: Option<DeviceId> },
    #[error("timed out")]
    Timeout,
    #[error("rate limited; retry after {retry_after:?}")]
    RateLimited { retry_after: Duration },
    #[error("vendor error {code}: {message}")]
    Vendor { code: String, message: String },
    #[error("incompatible protocol; supported: {}", supported.join(", "))]
    Incompatible { supported: Vec<String> },
    #[error("protocol error: {0}")]
    Protocol(String),
    #[error("secret store unavailable: {0}")]
    SecretStoreUnavailable(String),
    #[error("media error: {0}")]
    Media(#[from] MediaError),
    #[error("I/O error: {0}")]
    Io(String),
    #[error("internal error: {0}")]
    Internal(String),
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum MediaError {
    #[error("RTSP status {0}")]
    RtspStatus(u16),
    #[error("invalid media data")]
    InvalidData,
    #[error("decoder error: {0}")]
    Decoder(String),
    #[error("unsupported media")]
    Unsupported,
    #[error("FFmpeg libraries missing")]
    FfmpegMissing,
    #[error("encryption key wrong or missing")]
    EncryptionKey,
}

/// How a caller reacts to an error. `Error::retry_policy` is the only place that decides.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RetryPolicy {
    Never,
    AskUser,
    Backoff,
    After(Duration),
    CallSite,
}

/// Retry interval while the secret store is unavailable (arch section 7.1).
pub const SECRET_STORE_RETRY: Duration = Duration::from_secs(60);

impl Error {
    pub fn retry_policy(&self) -> RetryPolicy {
        match self {
            Error::NotSupported { .. } | Error::Incompatible { .. } | Error::Protocol(_) => {
                RetryPolicy::Never
            }
            Error::Auth { user_action: true } => RetryPolicy::AskUser,
            Error::Auth { user_action: false } => RetryPolicy::Never,
            Error::Offline { .. }
            | Error::Timeout
            | Error::Media(_)
            | Error::Io(_)
            | Error::Internal(_) => RetryPolicy::Backoff,
            Error::RateLimited { retry_after } => RetryPolicy::After(*retry_after),
            Error::Vendor { .. } => RetryPolicy::CallSite,
            Error::SecretStoreUnavailable(_) => RetryPolicy::After(SECRET_STORE_RETRY),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retry_policy_table() {
        assert_eq!(
            Error::Auth { user_action: true }.retry_policy(),
            RetryPolicy::AskUser
        );
        assert_eq!(
            Error::NotSupported {
                capability: CapabilityKind::Ptz
            }
            .retry_policy(),
            RetryPolicy::Never
        );
        assert_eq!(
            Error::Offline { device: None }.retry_policy(),
            RetryPolicy::Backoff
        );
        assert_eq!(
            Error::RateLimited {
                retry_after: Duration::from_secs(7)
            }
            .retry_policy(),
            RetryPolicy::After(Duration::from_secs(7))
        );
        assert_eq!(
            Error::Incompatible { supported: vec![] }.retry_policy(),
            RetryPolicy::Never
        );
        assert_eq!(Error::Timeout.retry_policy(), RetryPolicy::Backoff);
        assert_eq!(
            Error::Vendor {
                code: "E1".into(),
                message: "busy".into()
            }
            .retry_policy(),
            RetryPolicy::CallSite
        );
        assert_eq!(
            Error::SecretStoreUnavailable("0x5".into()).retry_policy(),
            RetryPolicy::After(SECRET_STORE_RETRY)
        );
        assert_eq!(
            Error::Media(MediaError::InvalidData).retry_policy(),
            RetryPolicy::Backoff
        );
    }

    #[test]
    fn display_never_contains_url_or_secret() {
        let all = [
            Error::NotSupported {
                capability: CapabilityKind::Live,
            },
            Error::Auth { user_action: false },
            Error::Offline {
                device: Some(DeviceId::lan("6f1c")),
            },
            Error::Offline { device: None },
            Error::Timeout,
            Error::RateLimited {
                retry_after: Duration::from_secs(3),
            },
            Error::Vendor {
                code: "E1".into(),
                message: "busy".into(),
            },
            Error::Incompatible {
                supported: vec!["camdeck-bridge/1".into()],
            },
            Error::Protocol("bad frame".into()),
            Error::SecretStoreUnavailable("0x5".into()),
            Error::Media(MediaError::RtspStatus(401)),
            Error::Media(MediaError::InvalidData),
            Error::Media(MediaError::Decoder("eof".into())),
            Error::Media(MediaError::Unsupported),
            Error::Media(MediaError::FfmpegMissing),
            Error::Media(MediaError::EncryptionKey),
            Error::Io("denied".into()),
            Error::Internal("oops".into()),
        ];
        for e in all {
            let s = e.to_string();
            assert!(!s.is_empty());
            assert!(!s.contains("rtsp://"), "{s}");
            assert!(!s.contains("FAKE"), "{s}");
        }
    }
}
