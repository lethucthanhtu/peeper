//! PKCE (RFC 7636) and the sign-in `state`.

use std::fmt;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64URL;
use sha2::{Digest as _, Sha256};
use zeroize::Zeroizing;

/// A code verifier and its S256 challenge. `Debug` never shows the verifier.
pub struct Pkce {
    verifier: Zeroizing<String>,
    challenge: String,
}

impl fmt::Debug for Pkce {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pkce")
            .field("verifier", &"<redacted>")
            .field("challenge", &self.challenge)
            .finish()
    }
}

impl Pkce {
    /// A fresh verifier from 32 random bytes (43 base64url characters). `None` if the OS random
    /// generator fails.
    pub fn generate() -> Option<Pkce> {
        let mut bytes = Zeroizing::new([0u8; 32]);
        getrandom::fill(&mut bytes[..]).ok()?;
        Some(Pkce::from_verifier(&B64URL.encode(&bytes[..])))
    }

    /// The pair for a known verifier (tests).
    pub fn from_verifier(verifier: &str) -> Pkce {
        Pkce {
            verifier: Zeroizing::new(verifier.to_owned()),
            challenge: challenge_of(verifier),
        }
    }

    pub fn verifier(&self) -> &str {
        &self.verifier
    }

    pub fn challenge(&self) -> &str {
        &self.challenge
    }
}

/// `BASE64URL(SHA256(verifier))` without padding.
pub fn challenge_of(verifier: &str) -> String {
    let digest = Sha256::digest(verifier.as_bytes());
    B64URL.encode(&digest[..])
}

/// A random `state` for one sign-in (24 bytes, base64url). `None` if the OS random generator
/// fails.
pub fn random_state() -> Option<String> {
    let mut bytes = [0u8; 24];
    getrandom::fill(&mut bytes).ok()?;
    Some(B64URL.encode(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_challenge_matches_the_rfc_7636_example() {
        // RFC 7636, Appendix B.
        let p = Pkce::from_verifier("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk");
        assert_eq!(p.challenge(), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
    }

    #[test]
    fn a_generated_verifier_is_43_url_safe_characters_and_fresh_each_time() {
        let a = Pkce::generate().unwrap();
        let b = Pkce::generate().unwrap();
        assert_eq!(a.verifier().len(), 43);
        assert!(
            a.verifier()
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
        );
        assert_ne!(a.verifier(), b.verifier());
        assert_eq!(a.challenge(), challenge_of(a.verifier()));
        assert!(!format!("{a:?}").contains(a.verifier()));
    }

    #[test]
    fn states_are_random_and_url_safe() {
        let a = random_state().unwrap();
        assert_eq!(a.len(), 32);
        assert_ne!(a, random_state().unwrap());
        assert!(
            a.bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
        );
    }
}
