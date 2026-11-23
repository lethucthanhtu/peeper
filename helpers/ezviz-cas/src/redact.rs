//! Secrets: a wrapper that never prints, and a scrubber for any text that leaves the process.

use std::fmt;

/// Holds a secret string (password, verification code, token). `Debug` and `Display` print
/// `<redacted>`; the bytes are overwritten on drop.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(s: impl Into<String>) -> Self {
        Self(s.into())
    }
    /// The only way to read the value; grep for it when auditing.
    pub fn expose(&self) -> &str {
        &self.0
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}

impl fmt::Display for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        // SAFETY: writing zeros keeps the String valid UTF-8.
        let bytes = unsafe { self.0.as_bytes_mut() };
        for b in bytes.iter_mut() {
            // Volatile so the optimiser cannot drop the wipe of a dead value.
            unsafe { std::ptr::write_volatile(b, 0) };
        }
    }
}

/// Replaces every occurrence of each non-trivial secret in `text` with `<redacted>`.
/// Secrets shorter than 4 characters are skipped so that short codes do not wipe digits
/// everywhere; callers must not put such values into free text in the first place.
pub fn scrub(text: &str, secrets: &[&Secret]) -> String {
    let mut out = text.to_owned();
    let mut list: Vec<&str> = secrets
        .iter()
        .map(|s| s.expose())
        .filter(|s| s.len() >= 4)
        .collect();
    list.sort_by_key(|s| std::cmp::Reverse(s.len()));
    for s in list {
        out = out.replace(s, "<redacted>");
    }
    out
}

/// Keys whose JSON string values are secrets in EZVIZ API responses and CAS structs.
pub const SECRET_KEYS: &[&str] = &[
    "password",
    "accesstoken",
    "access_token",
    "refreshtoken",
    "refresh_token",
    "sessionid",
    "rfsessionid",
    "featurecode",
    "ticket",
    "token",
    "vtdutoken",
    "stoken",
    "operationcode",
    "permanentkey",
    "key",
    "encryptkey",
    "verifycode",
    "validatecode",
    "smscode",
    "code",
    "cookie",
    "authorization",
    "clientid",
    "hik_token",
];

/// Lower-cases and strips `_`/`-` so `vtdu_token`, `vtduToken` and `VTDU-TOKEN` match.
pub fn is_secret_key(k: &str) -> bool {
    let norm: String = k
        .chars()
        .filter(|c| *c != '_' && *c != '-')
        .flat_map(char::to_lowercase)
        .collect();
    SECRET_KEYS.iter().any(|s| s.replace('_', "") == norm)
        || norm.ends_with("token")
        || norm.ends_with("key")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_and_display_hide_value() {
        let s = Secret::new("hunter2-very-secret");
        assert_eq!(format!("{s:?}"), "<redacted>");
        assert_eq!(format!("{s}"), "<redacted>");
        let wrapped = Some(("user", s.clone()));
        assert!(!format!("{wrapped:?}").contains("hunter2"));
        assert_eq!(s.expose(), "hunter2-very-secret");
    }

    #[test]
    fn scrub_replaces_all_occurrences_longest_first() {
        let a = Secret::new("ABCDEF");
        let b = Secret::new("ABCDEFGH1234");
        let t = scrub("x=ABCDEFGH1234 y=ABCDEF z=ABCDEF", &[&a, &b]);
        assert_eq!(t, "x=<redacted> y=<redacted> z=<redacted>");
    }

    #[test]
    fn scrub_ignores_tiny_values() {
        let s = Secret::new("12");
        assert_eq!(scrub("port 1234", &[&s]), "port 1234");
    }

    #[test]
    fn secret_key_detection() {
        for k in [
            "vtduToken",
            "VTDU_TOKEN",
            "sessionId",
            "permanentKey",
            "OperationCode",
            "password",
            "stoken",
        ] {
            assert!(is_secret_key(k), "{k}");
        }
        for k in [
            "deviceSerial",
            "channelNo",
            "resultCode",
            "streamType",
            "casIp",
        ] {
            assert!(!is_secret_key(k), "{k}");
        }
    }
}
