//! Error types of the crypto layer. None of them carries key material.

use crate::keyring::KeyId;

/// What can go wrong in the crypto layer. `Debug` and `Display` never show key bytes.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CryptoError {
    /// Authentication failed: wrong key, or the data, header or AAD was changed.
    #[error("wrong key or tampered data")]
    WrongKey,
    /// The envelope names a key id this keyring does not hold.
    #[error("unknown key id {0}")]
    UnknownKey(KeyId),
    /// Too short, wrong magic, wrong length or otherwise not parseable.
    #[error("malformed data")]
    BadFormat,
    /// The data uses a format version this build does not know.
    #[error("unsupported format version {0}")]
    UnsupportedVersion(u8),
    /// Argon2id parameters below the OWASP floor.
    #[error("key derivation parameters are too weak")]
    WeakKdf,
    /// The recovery code is malformed or does not match this account.
    #[error("invalid recovery code")]
    BadRecoveryCode,
    /// A wrapped keyring was not sent by a key this device trusts.
    #[error("wrapped keyring from an untrusted sender")]
    UntrustedSender,
    /// The operating system random generator failed.
    #[error("random number generator failure")]
    Rng,
}
