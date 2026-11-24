//! Owner: T2. Stream source descriptions handed from providers to media.

use std::fmt;
use std::time::SystemTime;

use url::Url;

use crate::caps::{Codec, HttpKind};
use crate::error::Error;
use crate::redact::redact_url;
use crate::secret::RtspAuth;

/// An `rtsp://` URL without userinfo. Credentials travel in [`RtspAuth`], never in the URL.
#[derive(Clone, PartialEq, Eq)]
pub struct RtspUrl(Url);

impl RtspUrl {
    pub fn parse(s: &str) -> Result<RtspUrl, Error> {
        // The input may carry credentials, so error texts never echo it.
        let url = Url::parse(s).map_err(|e| Error::Protocol(format!("invalid RTSP URL: {e}")))?;
        if url.scheme() != "rtsp" {
            return Err(Error::Protocol("URL scheme is not rtsp".into()));
        }
        if !url.username().is_empty() || url.password().is_some() {
            return Err(Error::Protocol("RTSP URL must not contain userinfo".into()));
        }
        if url.host_str().is_none_or(str::is_empty) {
            return Err(Error::Protocol("RTSP URL has no host".into()));
        }
        Ok(RtspUrl(url))
    }

    pub fn as_url(&self) -> &Url {
        &self.0
    }
}

/// Debug goes through redaction, so a stray `{:?}` never logs sensitive query values.
impl fmt::Debug for RtspUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("RtspUrl")
            .field(&redact_url(&self.0))
            .finish()
    }
}

/// Per-device protocol quirks, from the preset/quirk table.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct QuirkSet {
    pub lenient_sdp: bool,
}

/// Where the media pipeline pulls a stream from. Never holds a persistent secret.
#[derive(Clone, Debug)]
pub enum SourceDescriptor {
    Rtsp {
        url: RtspUrl,
        /// RTP/TCP interleaved only (ADR-0004).
        auth: Option<RtspAuth>,
        codec_hint: Option<Codec>,
        quirks: QuirkSet,
        /// Refresh the source before this time.
        expires_at: Option<SystemTime>,
    },
    /// A Windows named pipe (`\\.\pipe\...`) the core creates and the bridge helper connects
    /// to as the client (bridge protocol 7.3). It carries length-prefixed H.264/H.265 access
    /// units; the record type says which codec, so there is no codec hint here.
    Pipe { name: String },
    /// Reserved; v1 media returns `Error::NotSupported { capability: Live }`.
    Http {
        kind: HttpKind,
        url: Url,
        expires_at: Option<SystemTime>,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rtsp_url_rejects_userinfo() {
        assert!(
            RtspUrl::parse("rtsp://admin:FAKE@192.168.1.20:554/Streaming/Channels/101").is_err()
        );
        assert!(RtspUrl::parse("http://192.168.1.20/").is_err());
        assert!(RtspUrl::parse("rtsp://192.168.1.20:554/Streaming/Channels/101").is_ok());
    }

    #[test]
    fn rtsp_url_errors_never_echo_input() {
        for bad in [
            "rtsp://admin:FAKE@h/x",
            "http://FAKE/",
            "rtsp://admin@h/x",
            "not a url FAKE",
        ] {
            let e = RtspUrl::parse(bad).unwrap_err();
            assert!(matches!(e, Error::Protocol(_)));
            assert!(!e.to_string().contains("FAKE"), "{e}");
        }
    }

    #[test]
    fn rtsp_url_debug_is_redacted() {
        let u = RtspUrl::parse("rtsp://h:554/live?token=FAKE-TOKEN").unwrap();
        assert!(!format!("{u:?}").contains("FAKE"));
    }
}
