//! Where a tile's stream comes from. Credentials never live in the URL; the password is
//! private, `Debug` redacts it, and reports only ever see [`SourceSpec::redacted`].
use anyhow::{Result, bail};

#[derive(Clone)]
pub struct SourceSpec {
    pub url: url::Url,
    pub username: Option<String>,
    password: Option<String>,
}

impl std::fmt::Debug for SourceSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SourceSpec")
            .field("url", &self.redacted(0))
            .field("username", &self.username.as_ref().map(|_| "<set>"))
            .field("password", &self.password.as_ref().map(|_| "<redacted>"))
            .finish()
    }
}

impl SourceSpec {
    /// Rejects URLs with userinfo (credentials come only from env) and non-`rtsp` schemes.
    /// Error texts never echo the URL.
    pub fn parse(url: &str, username: Option<String>, password: Option<String>) -> Result<Self> {
        let Ok(parsed) = url::Url::parse(url) else {
            bail!("source URL is not a valid URL");
        };
        if !parsed.username().is_empty() || parsed.password().is_some() {
            bail!("source URL must not contain credentials; use S1_RTSP_USER / S1_RTSP_PASS");
        }
        if parsed.scheme() != "rtsp" {
            bail!("source URL scheme must be rtsp, got {:?}", parsed.scheme());
        }
        if parsed.host_str().is_none_or(str::is_empty) {
            bail!("source URL has no host");
        }
        let nonempty = |s: Option<String>| s.filter(|s| !s.is_empty());
        Ok(SourceSpec {
            url: parsed,
            username: nonempty(username),
            password: nonempty(password),
        })
    }

    /// `S1_URL_<index>` with `S1_RTSP_USER`/`S1_RTSP_PASS`; else the local MediaMTX path
    /// `rtsp://127.0.0.1:8554/s1-<codec>` without credentials.
    pub fn from_env_or_default(index: usize, codec: &str) -> Result<Self> {
        match std::env::var(format!("S1_URL_{index}")) {
            Ok(u) if !u.is_empty() => Self::parse(
                &u,
                std::env::var("S1_RTSP_USER").ok(),
                std::env::var("S1_RTSP_PASS").ok(),
            ),
            _ => Self::parse(&format!("rtsp://127.0.0.1:8554/s1-{codec}"), None, None),
        }
    }

    fn is_loopback(&self) -> bool {
        match self.url.host() {
            Some(url::Host::Ipv4(a)) => a.is_loopback(),
            Some(url::Host::Ipv6(a)) => a.is_loopback(),
            // `rtsp` is not a "special" scheme, so the url crate keeps IPs as opaque domains.
            Some(url::Host::Domain(d)) => {
                d.eq_ignore_ascii_case("localhost")
                    || d.trim_start_matches('[')
                        .trim_end_matches(']')
                        .parse::<std::net::IpAddr>()
                        .is_ok_and(|a| a.is_loopback())
            }
            None => false,
        }
    }

    /// Loopback: the full URL. Any other host: `rtsp://camera-<index><path>`.
    pub fn redacted(&self, index: usize) -> String {
        if self.is_loopback() {
            self.url.to_string()
        } else {
            format!("rtsp://camera-{index}{}", self.url.path())
        }
    }

    /// Removes the host and password from a (library) error text before it is shown or stored.
    pub fn scrub(&self, text: &str) -> String {
        let mut s = text.to_string();
        if let Some(p) = self.password.as_deref() {
            s = s.replace(p, "<redacted>");
        }
        if !self.is_loopback()
            && let Some(h) = self.url.host_str()
        {
            s = s.replace(h, "camera");
        }
        s
    }

    pub(crate) fn password(&self) -> Option<&str> {
        self.password.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &str = "s1-sentinel-secret";

    #[test]
    fn rejects_userinfo_in_url() {
        let err =
            SourceSpec::parse("rtsp://u:s1-sentinel-secret@10.0.0.5/x", None, None).unwrap_err();
        assert!(!format!("{err:#}").contains(SECRET), "{err:#}");
        assert!(!format!("{err:?}").contains(SECRET));
    }

    #[test]
    fn rejects_non_rtsp_scheme() {
        assert!(SourceSpec::parse("http://127.0.0.1:8554/x", None, None).is_err());
    }

    #[test]
    fn debug_redacts_password() {
        let spec =
            SourceSpec::parse("rtsp://10.0.0.5/x", Some("u".into()), Some(SECRET.into())).unwrap();
        assert!(!format!("{spec:?}").contains(SECRET));
        assert_eq!(spec.password(), Some(SECRET));
    }

    #[test]
    fn redacted_hides_camera_host() {
        let cam = SourceSpec::parse("rtsp://192.168.1.20:554/Streaming/Channels/101", None, None)
            .unwrap();
        assert_eq!(cam.redacted(1), "rtsp://camera-1/Streaming/Channels/101");
        let local = "rtsp://127.0.0.1:8554/s1-h264";
        assert_eq!(
            SourceSpec::parse(local, None, None).unwrap().redacted(1),
            local
        );
    }
}
