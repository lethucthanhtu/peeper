//! Recovery code: a one-time code that recovers the account when no signed-in device is left.
//!
//! The code is 120 random bits shown as 24 Crockford base32 characters in six groups of four
//! (`XXXX-XXXX-XXXX-XXXX-XXXX-XXXX`). It is high entropy, so Argon2id here is defence in depth, not
//! the only barrier. The code is never stored anywhere. Argon2id (salt from the recipient record,
//! the code bytes as password) yields a 32-byte seed that is an X25519 secret key, plus a
//! recovery authentication key derived from the seed with HKDF. The directory stores only the
//! [`RecoveryRecipient`] (salt, parameters and the derived public key) and a keyring wrapped for
//! that public key. The recovery wrap is authenticated with the authentication key (pre-shared-key
//! mode, see [`crate::device`]), which the account's devices hold and the directory never sees, so
//! the directory cannot plant a keyring of its own for the code holder. Whoever knows the code
//! re-derives both keys and unwraps the keyring. Making a new recipient replaces the old one, which
//! invalidates the old code.
//!
//! # Recipient bytes v1
//!
//! ```text
//! offset  size  field
//! 0       3     magic  b"PSR"
//! 3       1     version (1)
//! 4       4     id (u32 BE)
//! 8       4     m_kib (u32 BE)
//! 12      4     t (u32 BE)
//! 16      4     p (u32 BE)
//! 20      16    salt
//! 36      32    X25519 public key derived from the code
//! ```

use std::fmt;

use argon2::{Algorithm, Argon2, Params, Version};
use hkdf::Hkdf;
use sha2::Sha256;
use zeroize::Zeroizing;

use crate::device::{DevicePublic, DeviceSecret};
use crate::error::CryptoError;
use crate::util::{decode_char, encode, random_bytes};

const RECIPIENT_MAGIC: &[u8; 3] = b"PSR";
const RECIPIENT_VERSION: u8 = 1;
const RECIPIENT_LEN: usize = 3 + 1 + 4 + 4 + 4 + 4 + 16 + 32;
const CODE_BYTES: usize = 15;
const CODE_CHARS: usize = 24;
const RECOVERY_AUTH_INFO: &[u8] = b"peeper-sync/v2 recovery-auth";

/// Argon2id cost parameters, stored with the recipient so they can be raised later.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KdfParams {
    /// Memory in KiB.
    pub m_kib: u32,
    /// Passes.
    pub t: u32,
    /// Lanes.
    pub p: u32,
}

impl KdfParams {
    /// What new recipients use: RFC 9106 second recommended set (64 MiB, 3 passes, 4 lanes).
    pub const DEFAULT: KdfParams = KdfParams {
        m_kib: 65_536,
        t: 3,
        p: 4,
    };
    /// OWASP floor (19 MiB, 2 passes, 1 lane). Anything below it is `WeakKdf`.
    pub const FLOOR: KdfParams = KdfParams {
        m_kib: 19_456,
        t: 2,
        p: 1,
    };
    /// Upper bound a reader accepts (256 MiB, 10 passes, 16 lanes), so a malicious directory cannot
    /// make a device burn memory or time. Above it is `BadFormat`.
    pub const CEILING: KdfParams = KdfParams {
        m_kib: 262_144,
        t: 10,
        p: 16,
    };

    /// Check the parameters against [`KdfParams::FLOOR`] and [`KdfParams::CEILING`].
    pub fn validate(&self) -> Result<(), CryptoError> {
        let f = Self::FLOOR;
        if self.m_kib < f.m_kib || self.t < f.t || self.p < f.p {
            return Err(CryptoError::WeakKdf);
        }
        let c = Self::CEILING;
        if self.m_kib > c.m_kib || self.t > c.t || self.p > c.p {
            return Err(CryptoError::BadFormat);
        }
        Ok(())
    }
}

/// The recovery code. Secret: `Debug` is redacted and memory is wiped on drop.
pub struct RecoveryCode(Zeroizing<[u8; CODE_BYTES]>);

impl fmt::Debug for RecoveryCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RecoveryCode(<redacted>)")
    }
}

impl RecoveryCode {
    /// 120 fresh random bits.
    pub fn generate() -> Result<RecoveryCode, CryptoError> {
        let bytes = random_bytes::<CODE_BYTES>()?;
        Ok(RecoveryCode(Zeroizing::new(*bytes)))
    }

    /// The text to show once: `XXXX-XXXX-XXXX-XXXX-XXXX-XXXX`.
    pub fn display(&self) -> Zeroizing<String> {
        let chars = Zeroizing::new(encode(&self.0[..]));
        let mut out = Zeroizing::new(String::with_capacity(CODE_CHARS + 5));
        for (i, c) in chars.chars().enumerate() {
            if i > 0 && i % 4 == 0 {
                out.push('-');
            }
            out.push(c);
        }
        out
    }

    /// Read what the user typed. Case, spaces and dashes are ignored; `O` reads as `0`, `I` and `L`
    /// as `1`. Anything else outside the alphabet, or a wrong length, is `BadRecoveryCode`.
    pub fn parse(text: &str) -> Result<RecoveryCode, CryptoError> {
        let mut bytes = Zeroizing::new([0u8; CODE_BYTES]);
        let mut count = 0usize;
        let mut acc: u32 = 0;
        let mut bits = 0u32;
        let mut index = 0usize;
        for ch in text.chars() {
            if ch == '-' || ch.is_whitespace() {
                continue;
            }
            let upper = ch.to_ascii_uppercase();
            let normal = match upper {
                'O' => '0',
                'I' | 'L' => '1',
                other => other,
            };
            if !normal.is_ascii() || count == CODE_CHARS {
                return Err(CryptoError::BadRecoveryCode);
            }
            let value = decode_char(normal as u8).ok_or(CryptoError::BadRecoveryCode)?;
            count += 1;
            acc = (acc << 5) | u32::from(value);
            bits += 5;
            if bits >= 8 {
                bits -= 8;
                bytes[index] = ((acc >> bits) & 0xFF) as u8;
                index += 1;
                acc &= (1 << bits) - 1;
            }
        }
        if count != CODE_CHARS {
            return Err(CryptoError::BadRecoveryCode);
        }
        Ok(RecoveryCode(bytes))
    }
}

/// What the directory stores about the recovery code: no secret, only what is needed to re-derive
/// the key from the code and the public key to check and wrap against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryRecipient {
    /// Identifies this recovery code generation, so a replaced code is noticeable.
    pub id: u32,
    /// Public key derived from the code; the keyring is wrapped for it.
    pub public: DevicePublic,
    /// Random Argon2id salt.
    pub salt: [u8; 16],
    /// Argon2id cost used to derive the key.
    pub params: KdfParams,
}

impl RecoveryRecipient {
    /// Versioned bytes (layout in the module docs).
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(RECIPIENT_LEN);
        out.extend_from_slice(RECIPIENT_MAGIC);
        out.push(RECIPIENT_VERSION);
        out.extend_from_slice(&self.id.to_be_bytes());
        out.extend_from_slice(&self.params.m_kib.to_be_bytes());
        out.extend_from_slice(&self.params.t.to_be_bytes());
        out.extend_from_slice(&self.params.p.to_be_bytes());
        out.extend_from_slice(&self.salt);
        out.extend_from_slice(&self.public.0);
        out
    }

    /// Parse [`RecoveryRecipient::to_bytes`]. Parameters below the floor are `WeakKdf`, above the
    /// ceiling `BadFormat`.
    pub fn from_bytes(bytes: &[u8]) -> Result<RecoveryRecipient, CryptoError> {
        if bytes.len() < 4 || &bytes[..3] != RECIPIENT_MAGIC {
            return Err(CryptoError::BadFormat);
        }
        if bytes[3] != RECIPIENT_VERSION {
            return Err(CryptoError::UnsupportedVersion(bytes[3]));
        }
        if bytes.len() != RECIPIENT_LEN {
            return Err(CryptoError::BadFormat);
        }
        let u32_at = |at: usize| {
            let mut b = [0u8; 4];
            b.copy_from_slice(&bytes[at..at + 4]);
            u32::from_be_bytes(b)
        };
        let params = KdfParams {
            m_kib: u32_at(8),
            t: u32_at(12),
            p: u32_at(16),
        };
        params.validate()?;
        let mut salt = [0u8; 16];
        salt.copy_from_slice(&bytes[20..36]);
        let mut public = [0u8; 32];
        public.copy_from_slice(&bytes[36..68]);
        Ok(RecoveryRecipient {
            id: u32_at(4),
            public: DevicePublic(public),
            salt,
            params,
        })
    }
}

/// Argon2id over the code: the 32-byte seed both the recovery secret key and the recovery
/// authentication key come from.
fn derive(
    code: &RecoveryCode,
    salt: &[u8; 16],
    params: KdfParams,
) -> Result<Zeroizing<[u8; 32]>, CryptoError> {
    params.validate()?;
    let argon_params = Params::new(params.m_kib, params.t, params.p, Some(32))
        .map_err(|_| CryptoError::BadFormat)?;
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, argon_params);
    let mut seed = Zeroizing::new([0u8; 32]);
    argon
        .hash_password_into(&code.0[..], salt, &mut seed[..])
        .map_err(|_| CryptoError::BadFormat)?;
    Ok(seed)
}

/// Split the seed into the X25519 secret and the 32-byte authentication key
/// (`HKDF-SHA256(seed, info = "peeper-sync/v2 recovery-auth")`) that authenticates the recovery
/// wrap. Devices of the account keep the authentication key so they can rewrap for recovery after
/// a rotation; the directory never sees it.
fn split(seed: &[u8; 32]) -> Result<(DeviceSecret, Zeroizing<[u8; 32]>), CryptoError> {
    let mut auth = Zeroizing::new([0u8; 32]);
    Hkdf::<Sha256>::new(None, seed)
        .expand(RECOVERY_AUTH_INFO, &mut auth[..])
        .map_err(|_| CryptoError::BadFormat)?;
    Ok((DeviceSecret::from_bytes(&seed[..])?, auth))
}

/// Make the recipient record for a new recovery code, and the recovery authentication key. Costs
/// one Argon2id run. `params` below the floor give `WeakKdf`.
pub fn recovery_setup(
    code: &RecoveryCode,
    id: u32,
    params: KdfParams,
) -> Result<(RecoveryRecipient, Zeroizing<[u8; 32]>), CryptoError> {
    params.validate()?;
    let salt = *random_bytes::<16>()?;
    let (secret, auth) = split(&*derive(code, &salt, params)?)?;
    Ok((
        RecoveryRecipient {
            id,
            public: secret.public(),
            salt,
            params,
        },
        auth,
    ))
}

/// Derive the secret key and the recovery authentication key for `code`. A code that does not
/// match this recipient is `BadRecoveryCode`. Costs one Argon2id run.
pub fn recovery_secret(
    code: &RecoveryCode,
    recipient: &RecoveryRecipient,
) -> Result<(DeviceSecret, Zeroizing<[u8; 32]>), CryptoError> {
    let (secret, auth) = split(&*derive(code, &recipient.salt, recipient.params)?)?;
    if secret.public() != recipient.public {
        return Err(CryptoError::BadRecoveryCode);
    }
    Ok((secret, auth))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::{WrapAuth, WrapCheck, open_from, seal_to};

    fn fast() -> KdfParams {
        KdfParams::FLOOR
    }

    #[test]
    fn default_and_floor_match_the_brief() {
        assert_eq!(
            KdfParams::DEFAULT,
            KdfParams {
                m_kib: 65_536,
                t: 3,
                p: 4
            }
        );
        assert_eq!(
            KdfParams::FLOOR,
            KdfParams {
                m_kib: 19_456,
                t: 2,
                p: 1
            }
        );
        assert_eq!(KdfParams::DEFAULT.validate(), Ok(()));
        assert_eq!(KdfParams::FLOOR.validate(), Ok(()));
    }

    #[test]
    fn params_below_floor_are_weak_and_above_ceiling_bad_format() {
        for weak in [
            KdfParams {
                m_kib: 19_455,
                ..KdfParams::FLOOR
            },
            KdfParams {
                t: 1,
                ..KdfParams::FLOOR
            },
            KdfParams {
                p: 0,
                ..KdfParams::FLOOR
            },
        ] {
            assert_eq!(weak.validate(), Err(CryptoError::WeakKdf));
        }
        let huge = KdfParams {
            m_kib: KdfParams::CEILING.m_kib + 1,
            ..KdfParams::FLOOR
        };
        assert_eq!(huge.validate(), Err(CryptoError::BadFormat));
    }

    #[test]
    fn setup_refuses_weak_params() {
        let code = RecoveryCode::generate().unwrap();
        let weak = KdfParams {
            m_kib: 8,
            t: 1,
            p: 1,
        };
        assert_eq!(
            recovery_setup(&code, 1, weak).err(),
            Some(CryptoError::WeakKdf)
        );
    }

    #[test]
    fn code_display_has_six_groups_of_four() {
        let shown = RecoveryCode::generate().unwrap().display();
        assert_eq!(shown.len(), 29);
        let groups: Vec<&str> = shown.split('-').collect();
        assert_eq!(groups.len(), 6);
        assert!(groups.iter().all(|g| g.len() == 4));
    }

    #[test]
    fn code_display_parse_round_trip() {
        let code = RecoveryCode::generate().unwrap();
        let back = RecoveryCode::parse(&code.display()).unwrap();
        assert_eq!(code.0[..], back.0[..]);
    }

    #[test]
    fn two_codes_differ() {
        let a = RecoveryCode::generate().unwrap();
        let b = RecoveryCode::generate().unwrap();
        assert_ne!(a.0[..], b.0[..]);
    }

    #[test]
    fn parse_normalises_case_spaces_dashes_and_lookalikes() {
        let code = RecoveryCode::parse("0123-4567-89AB-CDEF-GHJK-MNPQ").unwrap();
        let messy = RecoveryCode::parse("  o123 4567  89ab-cdef ghjk mnpq ").unwrap();
        assert_eq!(code.0[..], messy.0[..]);
        let lower_l = RecoveryCode::parse("0l23-4567-89AB-CDEF-GHJK-MNPQ").unwrap();
        let upper_i = RecoveryCode::parse("0I23-4567-89AB-CDEF-GHJK-MNPQ").unwrap();
        let one = RecoveryCode::parse("0123-4567-89AB-CDEF-GHJK-MNPQ").unwrap();
        assert_eq!(lower_l.0[..], one.0[..]);
        assert_eq!(upper_i.0[..], one.0[..]);
        let no_dashes = RecoveryCode::parse("0123456789ABCDEFGHJKMNPQ").unwrap();
        assert_eq!(no_dashes.0[..], one.0[..]);
    }

    #[test]
    fn parse_rejects_bad_input() {
        for bad in [
            "",
            "0123-4567",
            "0123-4567-89AB-CDEF-GHJK-MNP",
            "0123-4567-89AB-CDEF-GHJK-MNPQ-0",
            "0123-4567-89AB-CDEF-GHJK-MNPU",
            "0123-4567-89AB-CDEF-GHJK-MNP!",
            "0123-4567-89AB-CDEF-GHJK-MNP\u{e9}",
        ] {
            assert_eq!(
                RecoveryCode::parse(bad).err(),
                Some(CryptoError::BadRecoveryCode),
                "{bad}"
            );
        }
    }

    #[test]
    fn debug_of_code_is_redacted() {
        let code = RecoveryCode::generate().unwrap();
        assert_eq!(format!("{code:?}"), "RecoveryCode(<redacted>)");
    }

    #[test]
    fn recovery_round_trip_unwraps_the_payload() {
        let code = RecoveryCode::generate().unwrap();
        let (recipient, auth) = recovery_setup(&code, 1, fast()).unwrap();
        let wrapped = seal_to(&recipient.public, WrapAuth::Psk(&auth), 4, b"r", b"data").unwrap();
        let typed = RecoveryCode::parse(&code.display()).unwrap();
        let (secret, auth_again) = recovery_secret(&typed, &recipient).unwrap();
        assert_eq!(*auth, *auth_again);
        let opened = open_from(&secret, &wrapped, WrapCheck::Psk(&auth_again), b"r").unwrap();
        assert_eq!(&opened.payload[..], b"data");
        assert_eq!(opened.epoch, 4);
    }

    #[test]
    fn auth_key_differs_from_the_secret_key_and_per_code() {
        let code = RecoveryCode::generate().unwrap();
        let (recipient, auth) = recovery_setup(&code, 1, fast()).unwrap();
        let (secret, _) = recovery_secret(&code, &recipient).unwrap();
        assert_ne!(*auth, *secret.to_bytes());
        let (_, other) = recovery_setup(&RecoveryCode::generate().unwrap(), 1, fast()).unwrap();
        assert_ne!(*auth, *other);
    }

    #[test]
    fn wrong_code_is_bad_recovery_code() {
        let code = RecoveryCode::generate().unwrap();
        let (recipient, _) = recovery_setup(&code, 1, fast()).unwrap();
        let other = RecoveryCode::generate().unwrap();
        assert_eq!(
            recovery_secret(&other, &recipient).err(),
            Some(CryptoError::BadRecoveryCode)
        );
    }

    #[test]
    fn regenerated_code_invalidates_the_old_one() {
        let old = RecoveryCode::generate().unwrap();
        let new = RecoveryCode::generate().unwrap();
        let (replaced, _) = recovery_setup(&new, 2, fast()).unwrap();
        assert_eq!(
            recovery_secret(&old, &replaced).err(),
            Some(CryptoError::BadRecoveryCode)
        );
        assert!(recovery_secret(&new, &replaced).is_ok());
    }

    #[test]
    fn same_code_gets_a_fresh_salt_each_setup() {
        let code = RecoveryCode::generate().unwrap();
        let (a, _) = recovery_setup(&code, 1, fast()).unwrap();
        let (b, _) = recovery_setup(&code, 1, fast()).unwrap();
        assert_ne!(a.salt, b.salt);
        assert_ne!(a.public, b.public);
    }

    #[test]
    fn recipient_bytes_round_trip() {
        let code = RecoveryCode::generate().unwrap();
        let (recipient, _) = recovery_setup(&code, 7, fast()).unwrap();
        let bytes = recipient.to_bytes();
        assert_eq!(bytes.len(), RECIPIENT_LEN);
        assert_eq!(&bytes[..4], b"PSR\x01");
        assert_eq!(RecoveryRecipient::from_bytes(&bytes).unwrap(), recipient);
    }

    #[test]
    fn recipient_from_bytes_checks_format_version_and_params() {
        let code = RecoveryCode::generate().unwrap();
        let good = recovery_setup(&code, 7, fast()).unwrap().0.to_bytes();
        assert_eq!(
            RecoveryRecipient::from_bytes(&good[..40]).err(),
            Some(CryptoError::BadFormat)
        );
        assert_eq!(
            RecoveryRecipient::from_bytes(&[]).err(),
            Some(CryptoError::BadFormat)
        );
        let mut magic = good.clone();
        magic[0] = b'X';
        assert_eq!(
            RecoveryRecipient::from_bytes(&magic).err(),
            Some(CryptoError::BadFormat)
        );
        let mut version = good.clone();
        version[3] = 9;
        assert_eq!(
            RecoveryRecipient::from_bytes(&version).err(),
            Some(CryptoError::UnsupportedVersion(9))
        );
        let mut weak = good.clone();
        weak[8..12].copy_from_slice(&1024u32.to_be_bytes());
        assert_eq!(
            RecoveryRecipient::from_bytes(&weak).err(),
            Some(CryptoError::WeakKdf)
        );
        let mut huge = good.clone();
        huge[8..12].copy_from_slice(&u32::MAX.to_be_bytes());
        assert_eq!(
            RecoveryRecipient::from_bytes(&huge).err(),
            Some(CryptoError::BadFormat)
        );
    }

    #[test]
    fn tampered_public_key_is_bad_recovery_code() {
        let code = RecoveryCode::generate().unwrap();
        let (mut recipient, _) = recovery_setup(&code, 1, fast()).unwrap();
        recipient.public = DeviceSecret::generate().unwrap().public();
        assert_eq!(
            recovery_secret(&code, &recipient).err(),
            Some(CryptoError::BadRecoveryCode)
        );
    }
}
