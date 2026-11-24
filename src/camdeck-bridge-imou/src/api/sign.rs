//! Imou Open Platform request signing.
//!
//! Every API request to the Imou Open Platform includes a `sign` field in the
//! `system` object, calculated as:
//! `sign = md5("time:<time>,nonce:<nonce>,appSecret:<appSecret>")` in lowercase hex.
//!
//! The signature MUST be redacted or masked in logs to avoid exposing material that
//! enables offline attacks against `appSecret`.

use md5::{Digest, Md5};

/// Calculates the MD5 request signature for an Imou Open Platform API call.
///
/// Signature format: `time:{time},nonce:{nonce},appSecret:{app_secret}`.
#[must_use]
pub fn sign_request(time: i64, nonce: &str, app_secret: &str) -> String {
    let payload = format!("time:{time},nonce:{nonce},appSecret:{app_secret}");
    let digest = Md5::digest(payload.as_bytes());
    format!("{digest:x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signature_matches_expected_md5() {
        // Test vector: time=1700000000, nonce="abc123nonce", appSecret="sec_xyz789"
        // String: "time:1700000000,nonce:abc123nonce,appSecret:sec_xyz789"
        let sign = sign_request(1700000000, "abc123nonce", "sec_xyz789");
        let expected = format!(
            "{:x}",
            Md5::digest(b"time:1700000000,nonce:abc123nonce,appSecret:sec_xyz789")
        );
        assert_eq!(sign, expected);
        assert_eq!(sign.len(), 32);
        assert!(sign.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn signature_is_deterministic() {
        let s1 = sign_request(1732500000, "unique-nonce-1", "my-app-secret");
        let s2 = sign_request(1732500000, "unique-nonce-1", "my-app-secret");
        assert_eq!(s1, s2);
    }
}
