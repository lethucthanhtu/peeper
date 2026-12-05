//! The HTTP client settings the cloud bridges share. TLS is not here: each bridge owns its
//! rustls dependency (ADR-0012), so this crate stays TLS-free.

use std::time::Duration;

/// Longest a cloud request may take.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
/// Longest a connection to the cloud may take to open.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// A base URL that replaces the real cloud host (tests, wiremock): trimmed, without a
/// trailing `/`. `None` unless it starts with `http://` or `https://`.
pub fn fixed_base_url(base: &str) -> Option<String> {
    let base = base.trim().trim_end_matches('/');
    (base.starts_with("http://") || base.starts_with("https://")).then(|| base.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_url_is_trimmed_and_must_be_http() {
        assert_eq!(
            fixed_base_url("  http://127.0.0.1:9/ ").as_deref(),
            Some("http://127.0.0.1:9")
        );
        assert_eq!(
            fixed_base_url("https://h.example//").as_deref(),
            Some("https://h.example")
        );
        assert_eq!(fixed_base_url("ftp://h.example"), None);
        assert_eq!(fixed_base_url("h.example"), None);
    }
}
