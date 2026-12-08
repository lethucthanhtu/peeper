//! Device keys, the pairing code and keyring wrapping.
//!
//! # Wrapped keyring v1
//!
//! ```text
//! offset  size  field
//! 0       3     magic  b"PSW"
//! 3       1     version (1)
//! 4       32    ephemeral X25519 public key
//! 36      24    random XChaCha20 nonce
//! 60      n+16  ciphertext || tag of the keyring bytes
//! ```
//!
//! The sender makes a fresh ephemeral X25519 key and computes the shared secret with the
//! recipient's public key. The wrapping key is HKDF-SHA256 over that secret with
//! `salt = ephemeral public || recipient public` and `info = "peeper-sync/v1 keyring-wrap"`.
//! The AEAD associated data is the 60 header bytes. Only the holder of the recipient's secret key
//! can unwrap; a directory that stores wrapped keyrings sees ciphertext only.

use std::fmt;

use hkdf::Hkdf;
use sha2::{Digest, Sha256};
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::Zeroizing;

use crate::error::CryptoError;
use crate::keyring::{Keyring, aead_decrypt, aead_encrypt};
use crate::util::{encode, random_bytes};

const WRAP_MAGIC: &[u8; 3] = b"PSW";
const WRAP_VERSION: u8 = 1;
const WRAP_HEADER_LEN: usize = 3 + 1 + 32 + 24;
const TAG_LEN: usize = 16;
const WRAP_INFO: &[u8] = b"peeper-sync/v1 keyring-wrap";
const PAIR_DOMAIN: &[u8] = b"peeper-pair/v1";

/// A device's long-lived X25519 secret key. Secret: `Debug` is redacted, memory is wiped on drop.
pub struct DeviceSecret(StaticSecret);

impl fmt::Debug for DeviceSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DeviceSecret(<redacted>)")
    }
}

impl DeviceSecret {
    /// A new random key from the OS CSPRNG.
    pub fn generate() -> Result<DeviceSecret, CryptoError> {
        let bytes = random_bytes::<32>()?;
        Ok(DeviceSecret(StaticSecret::from(*bytes)))
    }

    /// The matching public key.
    pub fn public(&self) -> DevicePublic {
        DevicePublic(PublicKey::from(&self.0).to_bytes())
    }

    /// The 32 secret bytes, for the local secret store only.
    pub fn to_bytes(&self) -> Zeroizing<[u8; 32]> {
        Zeroizing::new(self.0.to_bytes())
    }

    /// Restore from [`DeviceSecret::to_bytes`]; anything but 32 bytes is `BadFormat`.
    pub fn from_bytes(bytes: &[u8]) -> Result<DeviceSecret, CryptoError> {
        let bytes: Zeroizing<[u8; 32]> =
            Zeroizing::new(bytes.try_into().map_err(|_| CryptoError::BadFormat)?);
        Ok(DeviceSecret(StaticSecret::from(*bytes)))
    }
}

/// A device's X25519 public key. Public, so `Debug` prints it in hex.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct DevicePublic(pub [u8; 32]);

impl fmt::Debug for DevicePublic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DevicePublic(")?;
        for b in self.0 {
            write!(f, "{b:02x}")?;
        }
        f.write_str(")")
    }
}

/// Short code both devices show while pairing: 8 Crockford base32 characters (40 bits) taken from
/// `SHA-256("peeper-pair/v1" || public)`, written `ABCD-EFGH`. The user compares the two screens;
/// a directory that swapped in its own key would show a different code.
pub fn pairing_code(public: &DevicePublic) -> String {
    let digest = Sha256::new()
        .chain_update(PAIR_DOMAIN)
        .chain_update(public.0)
        .finalize();
    let chars = encode(&digest[..5]);
    format!("{}-{}", &chars[..4], &chars[4..])
}

/// A keyring encrypted for one recipient key (format in the module docs). Ciphertext, not secret.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct WrappedKeyring(pub Vec<u8>);

fn wrap_key(
    shared: &[u8; 32],
    eph_public: &[u8; 32],
    recipient: &[u8; 32],
) -> Result<Zeroizing<[u8; 32]>, CryptoError> {
    let mut salt = [0u8; 64];
    salt[..32].copy_from_slice(eph_public);
    salt[32..].copy_from_slice(recipient);
    let mut key = Zeroizing::new([0u8; 32]);
    Hkdf::<Sha256>::new(Some(&salt), shared)
        .expand(WRAP_INFO, &mut key[..])
        .map_err(|_| CryptoError::BadFormat)?;
    Ok(key)
}

/// Encrypt `keyring` so that only the owner of `recipient`'s secret key can read it.
pub fn wrap_for(
    recipient: &DevicePublic,
    keyring: &Keyring,
) -> Result<WrappedKeyring, CryptoError> {
    let eph = StaticSecret::from(*random_bytes::<32>()?);
    let eph_public = PublicKey::from(&eph).to_bytes();
    let shared = eph.diffie_hellman(&PublicKey::from(recipient.0));
    // A low-order recipient key would give an all-zero secret that anyone can compute.
    if !shared.was_contributory() {
        return Err(CryptoError::BadFormat);
    }
    let key = wrap_key(shared.as_bytes(), &eph_public, &recipient.0)?;
    let nonce = random_bytes::<24>()?;
    let mut out = Vec::with_capacity(WRAP_HEADER_LEN + 6 + 36 * 17 + TAG_LEN);
    out.extend_from_slice(WRAP_MAGIC);
    out.push(WRAP_VERSION);
    out.extend_from_slice(&eph_public);
    out.extend_from_slice(&*nonce);
    let ciphertext = aead_encrypt(&key, &nonce, &out, b"", &keyring.to_bytes())?;
    out.extend_from_slice(&ciphertext);
    Ok(WrappedKeyring(out))
}

/// Decrypt a keyring wrapped for this device. Any other device's secret gives `WrongKey`.
pub fn unwrap_with(
    secret: &DeviceSecret,
    wrapped: &WrappedKeyring,
) -> Result<Keyring, CryptoError> {
    let data = &wrapped.0;
    if data.len() < 4 || &data[..3] != WRAP_MAGIC {
        return Err(CryptoError::BadFormat);
    }
    if data[3] != WRAP_VERSION {
        return Err(CryptoError::UnsupportedVersion(data[3]));
    }
    if data.len() < WRAP_HEADER_LEN + TAG_LEN {
        return Err(CryptoError::BadFormat);
    }
    let mut eph_public = [0u8; 32];
    eph_public.copy_from_slice(&data[4..36]);
    let mut nonce = [0u8; 24];
    nonce.copy_from_slice(&data[36..WRAP_HEADER_LEN]);
    let shared = secret.0.diffie_hellman(&PublicKey::from(eph_public));
    if !shared.was_contributory() {
        return Err(CryptoError::WrongKey);
    }
    let key = wrap_key(shared.as_bytes(), &eph_public, &secret.public().0)?;
    let plain = Zeroizing::new(aead_decrypt(
        &key,
        &nonce,
        &data[..WRAP_HEADER_LEN],
        b"",
        &data[WRAP_HEADER_LEN..],
    )?);
    Keyring::from_bytes(&plain)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_secret_round_trips_and_derives_stable_public() {
        let s = DeviceSecret::generate().unwrap();
        let back = DeviceSecret::from_bytes(&*s.to_bytes()).unwrap();
        assert_eq!(s.public(), back.public());
        assert_ne!(s.public(), DeviceSecret::generate().unwrap().public());
    }

    #[test]
    fn device_secret_from_wrong_length_is_bad_format() {
        assert_eq!(
            DeviceSecret::from_bytes(&[1; 31]).err(),
            Some(CryptoError::BadFormat)
        );
        assert_eq!(
            DeviceSecret::from_bytes(&[1; 33]).err(),
            Some(CryptoError::BadFormat)
        );
    }

    #[test]
    fn debug_of_secret_never_shows_bytes_and_public_shows_hex() {
        let s = DeviceSecret::from_bytes(&[0xAB; 32]).unwrap();
        let shown = format!("{s:?}");
        assert_eq!(shown, "DeviceSecret(<redacted>)");
        assert!(!shown.to_lowercase().contains("ab"));
        let public = DevicePublic([0x0F; 32]);
        assert_eq!(
            format!("{public:?}"),
            format!("DevicePublic({})", "0f".repeat(32))
        );
    }

    #[test]
    fn pairing_code_is_deterministic_and_formatted() {
        let p = DeviceSecret::generate().unwrap().public();
        let code = pairing_code(&p);
        assert_eq!(code, pairing_code(&p));
        assert_eq!(code.len(), 9);
        assert_eq!(code.as_bytes()[4], b'-');
        assert!(
            code.chars()
                .filter(|c| *c != '-')
                .all(|c| "0123456789ABCDEFGHJKMNPQRSTVWXYZ".contains(c))
        );
        assert_ne!(
            code,
            pairing_code(&DeviceSecret::generate().unwrap().public())
        );
    }

    #[test]
    fn pairing_code_known_vector() {
        // SHA-256("peeper-pair/v1" || 32 zero bytes): first 5 bytes as Crockford base32.
        let digest = Sha256::new()
            .chain_update(b"peeper-pair/v1")
            .chain_update([0u8; 32])
            .finalize();
        let expected = encode(&digest[..5]);
        let code = pairing_code(&DevicePublic([0; 32]));
        assert_eq!(code, format!("{}-{}", &expected[..4], &expected[4..]));
    }

    #[test]
    fn wrap_unwrap_round_trip() {
        let device = DeviceSecret::generate().unwrap();
        let mut ring = Keyring::generate().unwrap();
        ring.rotate().unwrap();
        let envelope = ring.seal(b"aad", b"hello").unwrap();
        let wrapped = wrap_for(&device.public(), &ring).unwrap();
        let back = unwrap_with(&device, &wrapped).unwrap();
        assert_eq!(back.ids(), ring.ids());
        assert_eq!(back.open(b"aad", &envelope).unwrap(), b"hello");
    }

    #[test]
    fn wrapping_twice_gives_different_ciphertext() {
        let device = DeviceSecret::generate().unwrap();
        let ring = Keyring::generate().unwrap();
        assert_ne!(
            wrap_for(&device.public(), &ring).unwrap(),
            wrap_for(&device.public(), &ring).unwrap()
        );
    }

    #[test]
    fn wrong_device_cannot_unwrap() {
        let device = DeviceSecret::generate().unwrap();
        let other = DeviceSecret::generate().unwrap();
        let wrapped = wrap_for(&device.public(), &Keyring::generate().unwrap()).unwrap();
        assert_eq!(
            unwrap_with(&other, &wrapped).err(),
            Some(CryptoError::WrongKey)
        );
    }

    #[test]
    fn tampered_or_truncated_wrap_is_rejected() {
        let device = DeviceSecret::generate().unwrap();
        let good = wrap_for(&device.public(), &Keyring::generate().unwrap()).unwrap();
        for index in [10, 40, WRAP_HEADER_LEN + 3, good.0.len() - 1] {
            let mut bad = good.clone();
            bad.0[index] ^= 1;
            assert_eq!(
                unwrap_with(&device, &bad).err(),
                Some(CryptoError::WrongKey),
                "byte {index}"
            );
        }
        let short = WrappedKeyring(good.0[..WRAP_HEADER_LEN].to_vec());
        assert_eq!(
            unwrap_with(&device, &short).err(),
            Some(CryptoError::BadFormat)
        );
        let mut version = good.clone();
        version.0[3] = 7;
        assert_eq!(
            unwrap_with(&device, &version).err(),
            Some(CryptoError::UnsupportedVersion(7))
        );
        assert_eq!(
            unwrap_with(&device, &WrappedKeyring(vec![])).err(),
            Some(CryptoError::BadFormat)
        );
    }

    #[test]
    fn low_order_recipient_key_is_refused() {
        let ring = Keyring::generate().unwrap();
        assert_eq!(
            wrap_for(&DevicePublic([0; 32]), &ring).err(),
            Some(CryptoError::BadFormat)
        );
    }
}
