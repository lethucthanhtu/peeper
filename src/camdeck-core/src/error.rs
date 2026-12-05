//! Core error types.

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

#[cfg(test)]
mod tests {
    use super::*;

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
