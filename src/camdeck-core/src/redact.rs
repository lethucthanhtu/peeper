//! Owner: T2. Redaction of secrets in URLs and log text.

use std::fmt;

use url::Url;

use crate::source::RtspUrl;

/// Query keys whose values are masked, matched case-insensitively as substrings of the key.
pub const SENSITIVE_QUERY: &str = "pass|pwd|token|key|secret|code";

/// Display wrapper that prints a URL without userinfo and without sensitive query values.
pub struct Redacted<'a, T>(pub &'a T);

impl fmt::Display for Redacted<'_, Url> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&redact_url(self.0))
    }
}

impl fmt::Display for Redacted<'_, RtspUrl> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&redact_url(self.0.as_url()))
    }
}

/// `u` without userinfo and fragment, with `key=[REDACTED]` for every sensitive query key.
/// The query is rebuilt by hand (not via `query_pairs_mut`) so the brackets stay literal.
pub fn redact_url(u: &Url) -> String {
    let mut base = u.clone();
    // Both fail only for cannot-be-a-base URLs, which have no userinfo anyway.
    let _ = base.set_username("");
    let _ = base.set_password(None);
    base.set_query(None);
    base.set_fragment(None);
    let mut out = base.to_string();
    if let Some(query) = u.query() {
        out.push('?');
        for (i, pair) in query.split('&').enumerate() {
            if i > 0 {
                out.push('&');
            }
            let key = pair.split_once('=').map_or(pair, |(k, _)| k);
            if is_sensitive(key) {
                out.push_str(key);
                out.push_str("=[REDACTED]");
            } else {
                out.push_str(pair);
            }
        }
    }
    out
}

/// Matches the percent-decoded key, so `p%61ssword` is caught like `password`.
fn is_sensitive(key: &str) -> bool {
    // `key` holds no `&` or `=`, so it parses as at most one pair.
    let key = url::form_urlencoded::parse(key.as_bytes())
        .next()
        .map_or_else(String::new, |(k, _)| k.to_ascii_lowercase());
    SENSITIVE_QUERY
        .split('|')
        .any(|needle| key.contains(needle))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacted_drops_userinfo_and_sensitive_query() {
        let u = Url::parse("rtsp://u:p@h/x?token=FAKE-TOKEN&channel=1&AppKey=FAKE").unwrap();
        let s = Redacted(&u).to_string();
        assert!(!s.contains("FAKE") && !s.contains("u:p@"));
        assert!(s.contains("channel=1") && s.contains("token=[REDACTED]"));
    }

    #[test]
    fn redacted_handles_rtsp_url_fragment_and_bare_keys() {
        let u = RtspUrl::parse("rtsp://h:554/live?Password=FAKE&verify_code&ch=2#FAKE").unwrap();
        let s = Redacted(&u).to_string();
        assert_eq!(
            s,
            "rtsp://h:554/live?Password=[REDACTED]&verify_code=[REDACTED]&ch=2"
        );
    }

    #[test]
    fn redacted_matches_percent_encoded_keys() {
        let u = Url::parse("rtsp://cam/live?p%61ssword=FAKE-SECRET&channel=1").unwrap();
        assert_eq!(
            redact_url(&u),
            "rtsp://cam/live?p%61ssword=[REDACTED]&channel=1"
        );
    }

    #[test]
    fn redacted_plain_url_unchanged() {
        let plain = Url::parse("rtsp://h/live").unwrap();
        assert_eq!(redact_url(&plain), "rtsp://h/live");
    }
}
