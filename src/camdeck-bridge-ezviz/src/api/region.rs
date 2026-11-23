//! Region to API host. Only EZVIZ-owned host names are ever contacted: a region
//! typed by the user and an `apiDomain` returned by the cloud go through the same
//! check, so neither can steer the session id to a foreign host.

/// Host used when no region is given. The cloud answers 1100 with the right host.
pub(crate) const DEFAULT_HOST: &str = "apiieu.ezvizlife.com";

const SUFFIXES: [&str; 2] = [".ezvizlife.com", ".ezvizru.com"];

/// Returns the lowercase host when `candidate` is a plain host name (no scheme,
/// port, path or user info) under an EZVIZ domain.
pub(crate) fn validated_host(candidate: &str) -> Option<String> {
    let host = candidate.trim().to_ascii_lowercase();
    if host.is_empty() || host.len() > 253 {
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
    labels_ok.then_some(host)
}

/// API host for a user-supplied region; anything unusable falls back to the default.
pub(crate) fn host_for(region: Option<&str>) -> String {
    region
        .and_then(validated_host)
        .unwrap_or_else(|| DEFAULT_HOST.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn none_and_empty_use_the_default_host() {
        assert_eq!(host_for(None), DEFAULT_HOST);
        assert_eq!(host_for(Some("")), DEFAULT_HOST);
        assert_eq!(host_for(Some("   ")), DEFAULT_HOST);
    }

    #[test]
    fn ezviz_hosts_are_accepted_and_lowercased() {
        assert_eq!(host_for(Some("apiirus.ezvizru.com")), "apiirus.ezvizru.com");
        assert_eq!(
            host_for(Some(" ApiiAS.EzvizLife.com ")),
            "apiias.ezvizlife.com"
        );
        assert_eq!(host_for(Some("a.b.ezvizlife.com")), "a.b.ezvizlife.com");
    }

    #[test]
    fn foreign_or_malformed_hosts_fall_back() {
        for bad in [
            "evil.example.com",
            "ezvizlife.com",
            ".ezvizlife.com",
            "evil-ezvizlife.com",
            "apiieu.ezvizlife.com.evil.com",
            "https://apiieu.ezvizlife.com",
            "apiieu.ezvizlife.com:8443",
            "apiieu.ezvizlife.com/path",
            "user@apiieu.ezvizlife.com",
            "a..ezvizlife.com",
            "-a.ezvizlife.com",
            "127.0.0.1",
        ] {
            assert_eq!(host_for(Some(bad)), DEFAULT_HOST, "{bad}");
            assert!(validated_host(bad).is_none(), "{bad}");
        }
    }
}
