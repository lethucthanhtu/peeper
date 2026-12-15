//! The Imou API host allow-list. The accessToken and every signed call go only to an
//! `https` host under an Imou API domain. A `currentDomain` from the token reply, a domain
//! loaded from stored or synced credentials and the domain of each call all pass this one
//! check, so none of them can steer the token to a foreign or LAN host.

use super::{ApiError, DEFAULT_API_HOST};

/// The API domains of the Imou Open Platform: `openapi[-<dc>].easy4ip.com` worldwide and
/// `openapi.lechange.cn` in China.
const SUFFIXES: [&str; 2] = [".easy4ip.com", ".lechange.cn"];

/// Returns `https://<host>` in lowercase when `candidate` is an `https` URL of a host under
/// an Imou API domain, with at most a trailing `/` and the default port 443. A different
/// scheme or port, user info, a path, a query, an IP literal or a trailing dot is refused.
pub(crate) fn validated_api_base(candidate: &str) -> Option<String> {
    let candidate = candidate.trim();
    let scheme = candidate.get(..8)?;
    if !scheme.eq_ignore_ascii_case("https://") {
        return None;
    }
    let rest = &candidate[8..];
    let rest = rest.strip_suffix('/').unwrap_or(rest);
    let host = rest
        .strip_suffix(":443")
        .unwrap_or(rest)
        .to_ascii_lowercase();
    if host.len() > 253 {
        return None;
    }
    let suffix = SUFFIXES.iter().find(|s| host.ends_with(**s))?;
    let prefix = &host[..host.len() - suffix.len()];
    let labels_ok = prefix.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    });
    labels_ok.then(|| format!("https://{host}"))
}

/// The checked API base for a stored or synced domain; an empty one means the default.
pub(crate) fn stored_api_base(domain: &str) -> Result<String, ApiError> {
    if domain.is_empty() {
        return Ok(DEFAULT_API_HOST.to_string());
    }
    validated_api_base(domain).ok_or(ApiError::ForeignApiDomain)
}

/// The session domain after a token reply: the reply's `currentDomain` once checked, or
/// `current` when the reply names none.
pub(crate) fn reply_api_base(reply: Option<String>, current: &str) -> Result<String, ApiError> {
    match reply {
        Some(domain) => validated_api_base(&domain).ok_or(ApiError::ForeignApiDomain),
        None => Ok(current.to_string()),
    }
}

/// The URL of `endpoint` on the session's API host, checked on every call.
pub(crate) fn api_url(session_domain: &str, endpoint: &str) -> Result<String, ApiError> {
    let base = stored_api_base(session_domain)?;
    Ok(format!("{base}/{}", endpoint.trim_start_matches('/')))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imou_hosts_are_accepted_in_canonical_form() {
        for (good, canonical) in [
            ("https://openapi.easy4ip.com", "https://openapi.easy4ip.com"),
            (
                "https://openapi-sg.easy4ip.com/",
                "https://openapi-sg.easy4ip.com",
            ),
            (
                "https://openapi-or.easy4ip.com:443",
                "https://openapi-or.easy4ip.com",
            ),
            (
                " HTTPS://OpenAPI-FK.EASY4IP.COM ",
                "https://openapi-fk.easy4ip.com",
            ),
            ("https://openapi.lechange.cn", "https://openapi.lechange.cn"),
            ("https://a.b.easy4ip.com", "https://a.b.easy4ip.com"),
            (
                "HTTPS://OPENAPI.EASY4IP.COM:443/",
                "https://openapi.easy4ip.com",
            ),
        ] {
            assert_eq!(
                validated_api_base(good).as_deref(),
                Some(canonical),
                "{good}"
            );
        }
    }

    #[test]
    fn foreign_or_malformed_domains_are_refused() {
        for bad in [
            "",
            "openapi.easy4ip.com",
            "http://openapi.easy4ip.com",
            "ftp://openapi.easy4ip.com",
            "https://",
            "https://easy4ip.com",
            "https://.easy4ip.com",
            "https://evil-easy4ip.com",
            "https://evil.example",
            "https://imou.example.evil.com",
            "https://openapi.easy4ip.com.evil.com",
            "https://openapi.easy4ip.com.",
            "https://openapi.easy4ip.com./",
            "https://openapi.easy4ip.com:8443",
            "https://openapi.easy4ip.com:443:443",
            "https://openapi.easy4ip.com/openapi",
            "https://openapi.easy4ip.com?x=1",
            "https://user@openapi.easy4ip.com",
            "https://evil.com@openapi.easy4ip.com",
            "https://127.0.0.1",
            "https://10.0.0.1:443",
            "https://[::1]",
            "https://a..easy4ip.com",
            "https://-a.easy4ip.com",
            "https://ä.easy4ip.com",
            "https://a-.easy4ip.com",
            "https://evil.com#.easy4ip.com",
            "https://a.easy4ip.com\\@evil.com",
            "https://evil%2ecom.easy4ip.com",
            "https://a b.easy4ip.com",
            "https://a\nb.easy4ip.com",
            "https://openapi.easy4ip.com:0443",
            "https://openapi.easy4ip.com//",
            "https://evil-lechange.cn",
            "https://lechange.cn.evil.com",
        ] {
            assert!(validated_api_base(bad).is_none(), "{bad}");
        }
        let long_label = format!("https://{}.easy4ip.com", "a".repeat(64));
        let long_host = format!("https://{}easy4ip.com", "a.".repeat(125));
        for bad in [long_label, long_host] {
            assert!(validated_api_base(&bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn a_missing_reply_domain_keeps_the_current_one() {
        assert_eq!(
            reply_api_base(None, DEFAULT_API_HOST).unwrap(),
            DEFAULT_API_HOST
        );
        assert!(matches!(
            reply_api_base(Some("https://evil.example".into()), DEFAULT_API_HOST),
            Err(ApiError::ForeignApiDomain)
        ));
    }

    #[test]
    fn calls_use_the_default_host_for_an_empty_domain() {
        assert_eq!(
            api_url("", "/openapi/accessToken").unwrap(),
            "https://openapi.easy4ip.com/openapi/accessToken"
        );
        assert!(matches!(
            api_url("http://127.0.0.1:8080", "openapi/accessToken"),
            Err(ApiError::ForeignApiDomain)
        ));
    }
}
