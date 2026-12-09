//! Which sync backend this build talks to.
//!
//! Sync exists only when the build was compiled with both `PEEPER_SYNC_URL` (the project's
//! `https://<project-ref>.supabase.co`) and `PEEPER_SYNC_ANON_KEY` (its public anon key). The
//! release workflow passes them from GitHub Actions variables; the public repo never holds them.
//! A debug build also reads the same names from the environment at run time, which override the
//! compiled values, so a developer can point a build at their own project. A release build
//! ignores the run-time environment.

use std::fmt;

/// Environment variable with the project URL.
pub const URL_VAR: &str = "PEEPER_SYNC_URL";
/// Environment variable with the project's anon key.
pub const KEY_VAR: &str = "PEEPER_SYNC_ANON_KEY";
/// Longest anon key accepted.
const MAX_KEY_LEN: usize = 4096;

/// A checked sync backend address and its public anon key.
#[derive(Clone, PartialEq, Eq)]
pub struct SyncConfig {
    host: String,
    port: u16,
    anon_key: String,
}

impl fmt::Debug for SyncConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SyncConfig")
            .field("anon_key", &"<redacted>")
            .finish_non_exhaustive()
    }
}

impl SyncConfig {
    /// Checks `url` (HTTPS, a host and optional port, nothing else) and `anon_key` (printable
    /// ASCII without spaces, so it can go into a header as is).
    pub fn new(url: &str, anon_key: &str) -> Option<SyncConfig> {
        let rest = url.trim().strip_prefix("https://")?;
        let authority = rest.strip_suffix('/').unwrap_or(rest);
        if authority.is_empty() || authority.contains(['/', '?', '#', '@', '\\']) {
            return None;
        }
        let (host, port) = match authority.rsplit_once(':') {
            Some((host, port)) => (host, port.parse::<u16>().ok().filter(|p| *p != 0)?),
            None => (authority, 443),
        };
        let host = host.to_ascii_lowercase();
        let host_ok = !host.is_empty()
            && !host.starts_with(['.', '-'])
            && !host.ends_with('.')
            && host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'));
        let anon_key = anon_key.trim();
        let key_ok = !anon_key.is_empty()
            && anon_key.len() <= MAX_KEY_LEN
            && anon_key.bytes().all(|b| b.is_ascii_graphic());
        (host_ok && key_ok).then(|| SyncConfig {
            host,
            port,
            anon_key: anon_key.to_owned(),
        })
    }

    /// `https://host[:port]`, without a trailing slash.
    pub fn base(&self) -> String {
        if self.port == 443 {
            format!("https://{}", self.host)
        } else {
            format!("https://{}:{}", self.host, self.port)
        }
    }

    /// The only host requests may go to.
    pub fn host(&self) -> &str {
        &self.host
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// The public anon key, sent as `apikey`.
    pub fn anon_key(&self) -> &str {
        &self.anon_key
    }
}

/// Picks the config from compiled values and, when `runtime` is given (debug builds), the
/// run-time environment, whose non-empty values win. Empty counts as unset. `None` unless both a
/// valid URL and a key are left.
pub fn resolve(
    compiled_url: Option<&str>,
    compiled_key: Option<&str>,
    runtime: Option<(Option<String>, Option<String>)>,
) -> Option<SyncConfig> {
    let set = |v: Option<&str>| {
        v.map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_owned)
    };
    let (mut url, mut key) = (set(compiled_url), set(compiled_key));
    if let Some((run_url, run_key)) = runtime {
        url = set(run_url.as_deref()).or(url);
        key = set(run_key.as_deref()).or(key);
    }
    SyncConfig::new(&url?, &key?)
}

/// This build's config: compiled values, plus the run-time environment in a debug build.
pub fn from_build() -> Option<SyncConfig> {
    let runtime =
        cfg!(debug_assertions).then(|| (std::env::var(URL_VAR).ok(), std::env::var(KEY_VAR).ok()));
    resolve(
        option_env!("PEEPER_SYNC_URL"),
        option_env!("PEEPER_SYNC_ANON_KEY"),
        runtime,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const URL: &str = "https://abc.supabase.co";

    #[test]
    fn sync_is_off_unless_both_values_are_set() {
        assert!(resolve(None, None, None).is_none());
        assert!(resolve(Some(URL), None, None).is_none());
        assert!(resolve(None, Some("k"), None).is_none());
        assert!(resolve(Some(""), Some("k"), None).is_none());
        assert!(resolve(Some(URL), Some("  "), None).is_none());
        let on = resolve(Some(URL), Some("k"), None).unwrap();
        assert_eq!(on.base(), URL);
        assert_eq!(on.anon_key(), "k");
    }

    #[test]
    fn runtime_values_override_only_when_allowed_and_not_empty() {
        let dev = || {
            Some((
                Some("https://dev.example.com/".to_owned()),
                Some(String::new()),
            ))
        };
        let cfg = resolve(Some(URL), Some("k"), dev()).unwrap();
        assert_eq!(cfg.host(), "dev.example.com");
        assert_eq!(cfg.anon_key(), "k");
        // A release build passes no runtime values: the environment changes nothing.
        assert_eq!(resolve(Some(URL), Some("k"), None).unwrap().base(), URL);
        // Runtime values alone turn sync on in a debug build.
        let only = Some((Some(URL.to_owned()), Some("dev".to_owned())));
        assert!(resolve(None, None, only).is_some());
    }

    #[test]
    fn only_a_plain_https_origin_is_accepted() {
        for bad in [
            "http://abc.supabase.co",
            "abc.supabase.co",
            "https://",
            "https://abc.supabase.co/rest",
            "https://u@abc.supabase.co",
            "https://abc.supabase.co?x",
            "https://abc.supabase.co:0",
            "https://abc.supabase.co:99999",
            "https://-abc.co",
            "https://ab c.co",
        ] {
            assert!(SyncConfig::new(bad, "k").is_none(), "{bad}");
        }
        let c = SyncConfig::new("https://ABC.example.com:8443/", "k").unwrap();
        assert_eq!(c.base(), "https://abc.example.com:8443");
        assert_eq!(c.port(), 8443);
    }

    #[test]
    fn a_key_that_could_break_a_header_is_refused_and_never_printed() {
        assert!(SyncConfig::new(URL, "a\r\nX: y").is_none());
        assert!(SyncConfig::new(URL, "a b").is_none());
        assert!(SyncConfig::new(URL, &"k".repeat(MAX_KEY_LEN + 1)).is_none());
        let c = SyncConfig::new(URL, "sekrit-anon").unwrap();
        assert!(!format!("{c:?}").contains("sekrit"));
    }
}
