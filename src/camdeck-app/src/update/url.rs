//! URL checks for the update download: HTTPS only, GitHub hosts only.

/// Whether `host` may serve an update: GitHub itself, its API, and the GitHub-owned CDN that a
/// release download redirects to (`objects.githubusercontent.com`,
/// `release-assets.githubusercontent.com`).
pub fn allowed_host(host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    host == "github.com"
        || host == "api.github.com"
        || host
            .strip_suffix(".githubusercontent.com")
            .is_some_and(|prefix| {
                !prefix.is_empty()
                    && prefix.split('.').all(|l| {
                        !l.is_empty() && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                    })
            })
}

/// The parts of an `https://` URL that WinHTTP needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpsUrl {
    pub host: String,
    pub port: u16,
    /// Path and query, starting with `/`.
    pub path: String,
}

/// Parses `url`. `None` unless it is `https://<allowed host>[:443]/...` with no user info.
pub fn parse_https(url: &str) -> Option<HttpsUrl> {
    let rest = url.strip_prefix("https://")?;
    let (authority, path) = match rest.find(['/', '?', '#']) {
        Some(i) if rest.as_bytes()[i] == b'/' => (&rest[..i], rest[i..].to_owned()),
        Some(i) if rest.as_bytes()[i] == b'?' => (&rest[..i], format!("/{}", &rest[i..])),
        Some(i) => (&rest[..i], "/".to_owned()),
        None => (rest, "/".to_owned()),
    };
    if authority.contains('@') || authority.contains('\\') {
        return None;
    }
    let (host, port) = match authority.split_once(':') {
        Some((h, p)) => (h, p.parse::<u16>().ok()?),
        None => (authority, 443),
    };
    if port != 443 || !allowed_host(host) {
        return None;
    }
    let path = path.split('#').next().unwrap_or("/").to_owned();
    if path.chars().any(|c| c.is_control() || c == ' ') {
        return None;
    }
    Some(HttpsUrl {
        host: host.to_ascii_lowercase(),
        port,
        path,
    })
}

/// Resolves a `Location` header against the URL it came from. Absolute `https://` URLs and
/// root-relative paths are understood; anything else (including `http://`) is `None`.
pub fn resolve_redirect(base: &HttpsUrl, location: &str) -> Option<String> {
    if location.starts_with("https://") {
        Some(location.to_owned())
    } else if location.starts_with('/') && !location.starts_with("//") {
        Some(format!("https://{}{}", base.host, location))
    } else {
        None
    }
}

/// The URL to follow for a redirect from `base` to `location`: it must resolve to an HTTPS URL
/// that [`parse_https`] accepts (allowed host, port 443, no user info). Anything else is `None`.
pub fn redirect_target(base: &HttpsUrl, location: &str) -> Option<String> {
    resolve_redirect(base, location).filter(|u| parse_https(u).is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_github_hosts_are_allowed() {
        assert!(allowed_host("github.com"));
        assert!(allowed_host("API.github.com"));
        assert!(allowed_host("objects.githubusercontent.com"));
        assert!(allowed_host("release-assets.githubusercontent.com"));
        assert!(!allowed_host("githubusercontent.com"));
        assert!(!allowed_host("evilgithub.com"));
        assert!(!allowed_host("github.com.evil.example"));
        assert!(!allowed_host("x.githubusercontent.com.evil.example"));
        assert!(!allowed_host(".githubusercontent.com"));
        assert!(!allowed_host("a b.githubusercontent.com"));
    }

    #[test]
    fn parse_https_accepts_release_urls() {
        let u = parse_https("https://github.com/o/r/releases/download/v1.2.3/a.msi").unwrap();
        assert_eq!(u.host, "github.com");
        assert_eq!(u.port, 443);
        assert_eq!(u.path, "/o/r/releases/download/v1.2.3/a.msi");
        let u = parse_https("https://objects.githubusercontent.com:443/x?y=1").unwrap();
        assert_eq!(u.path, "/x?y=1");
        assert_eq!(parse_https("https://github.com").unwrap().path, "/");
        assert_eq!(parse_https("https://github.com?a=1").unwrap().path, "/?a=1");
    }

    #[test]
    fn parse_https_refuses_everything_else() {
        for bad in [
            "http://github.com/x",
            "https://evil.example/x",
            "https://github.com@evil.example/x",
            "https://user@github.com/x",
            "https://github.com:8443/x",
            "https://github.com:abc/x",
            "ftp://github.com/x",
            "//github.com/x",
            "github.com/x",
            "https://github.com/a b",
            "https://github.com\\@evil.example/x",
        ] {
            assert_eq!(parse_https(bad), None, "{bad}");
        }
    }

    #[test]
    fn redirects_resolve_to_https_only() {
        let base = parse_https("https://github.com/a").unwrap();
        assert_eq!(
            resolve_redirect(&base, "https://objects.githubusercontent.com/z").as_deref(),
            Some("https://objects.githubusercontent.com/z")
        );
        assert_eq!(
            resolve_redirect(&base, "/b/c").as_deref(),
            Some("https://github.com/b/c")
        );
        assert_eq!(resolve_redirect(&base, "http://github.com/b"), None);
        assert_eq!(resolve_redirect(&base, "//evil.example/b"), None);
        assert_eq!(resolve_redirect(&base, "b/c"), None);
    }

    #[test]
    fn a_redirect_off_the_allowed_hosts_is_not_followed() {
        let base = parse_https("https://github.com/o/r/releases/download/v1.0.0/a.msi").unwrap();
        for bad in [
            "https://evil.example/a.msi",
            "https://github.com.evil.example/a.msi",
            "https://objects.githubusercontent.com.evil.example/a.msi",
            "https://githubusercontent.com/a.msi",
            "https://user@objects.githubusercontent.com/a.msi",
            "https://objects.githubusercontent.com:8443/a.msi",
            "http://objects.githubusercontent.com/a.msi",
            "//evil.example/a.msi",
            "ftp://github.com/a.msi",
            "a.msi",
        ] {
            assert_eq!(redirect_target(&base, bad), None, "{bad}");
        }
        for good in [
            "https://objects.githubusercontent.com/a.msi?sig=1",
            "https://release-assets.githubusercontent.com/a.msi",
        ] {
            assert_eq!(redirect_target(&base, good).as_deref(), Some(good));
        }
        assert_eq!(
            redirect_target(&base, "/o/r/a.msi").as_deref(),
            Some("https://github.com/o/r/a.msi")
        );
    }
}
