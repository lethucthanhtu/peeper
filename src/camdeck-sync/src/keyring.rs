//! The account keyring and the record envelope.
//!
//! # Record envelope v1
//!
//! ```text
//! offset  size  field
//! 0       3     magic  b"PSE"
//! 3       1     version (1)
//! 4       4     key id, u32 big endian
//! 8       24    random XChaCha20 nonce
//! 32      n+16  ciphertext || Poly1305 tag
//! ```
//!
//! The AEAD associated data is the 32 header bytes (magic through nonce) followed by the caller's
//! `aad`. Changing the key id, the nonce or the caller's `aad` therefore fails authentication.
//! A fresh random nonce is drawn per record; 192 bits make a collision negligible.
//!
//! # Keyring bytes v1
//!
//! `version(1) | current id (u32 BE) | count (u8) | count x (id u32 BE | key 32 bytes)`, ids
//! strictly ascending. This is what gets wrapped for a device and stored in the secret store.

use std::fmt;

use chacha20poly1305::{
    KeyInit, XChaCha20Poly1305,
    aead::{Aead, Payload},
};
use zeroize::{Zeroize, Zeroizing};

use crate::error::CryptoError;
use crate::util::random_bytes;

const MAGIC: &[u8; 3] = b"PSE";
const ENVELOPE_VERSION: u8 = 1;
const NONCE_LEN: usize = 24;
const TAG_LEN: usize = 16;
const HEADER_LEN: usize = 3 + 1 + 4 + NONCE_LEN;
const KEYRING_VERSION: u8 = 1;
/// Older keys kept next to the current one, so records written before a rotation stay readable.
const MAX_OLD_KEYS: usize = 16;

/// Identifies one key of a keyring; it is written into every envelope.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct KeyId(pub u32);

impl fmt::Display for KeyId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// One 256-bit key, wiped on drop.
#[derive(Clone)]
struct Key([u8; 32]);

impl Drop for Key {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

/// The account keys: one current key plus up to 16 older ones. Secret; `Debug` shows only ids.
#[derive(Clone)]
pub struct Keyring {
    current: KeyId,
    /// Sorted by id, ascending; always contains `current`.
    keys: Vec<(KeyId, Key)>,
}

impl fmt::Debug for Keyring {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Keyring")
            .field("current", &self.current)
            .field("keys", &self.keys.len())
            .finish_non_exhaustive()
    }
}

impl Keyring {
    /// A new keyring with one random key, `KeyId(1)`.
    pub fn generate() -> Result<Keyring, CryptoError> {
        let key = random_bytes::<32>()?;
        Ok(Keyring {
            current: KeyId(1),
            keys: vec![(KeyId(1), Key(*key))],
        })
    }

    /// The id new records are sealed under.
    pub fn current_id(&self) -> KeyId {
        self.current
    }

    /// All retained ids, ascending.
    pub fn ids(&self) -> Vec<KeyId> {
        self.keys.iter().map(|(id, _)| *id).collect()
    }

    /// Add a new random key with the next id and make it current. Keeps at most 16 older keys;
    /// the oldest is dropped (and wiped) beyond that.
    pub fn rotate(&mut self) -> Result<KeyId, CryptoError> {
        // An id counter that wraps would reuse a key id; refuse instead (unreachable in practice).
        let next = KeyId(
            self.current
                .0
                .checked_add(1)
                .ok_or(CryptoError::BadFormat)?,
        );
        let key = random_bytes::<32>()?;
        self.keys.push((next, Key(*key)));
        self.current = next;
        if self.keys.len() > MAX_OLD_KEYS + 1 {
            self.keys.remove(0);
        }
        Ok(next)
    }

    fn key(&self, id: KeyId) -> Option<&Key> {
        self.keys.iter().find(|(k, _)| *k == id).map(|(_, key)| key)
    }

    /// Encrypt `plaintext` under the current key. `aad` is authenticated, not stored: the caller
    /// must pass the same bytes to [`Keyring::open`] (see `record_aad`).
    pub fn seal(&self, aad: &[u8], plaintext: &[u8]) -> Result<Vec<u8>, CryptoError> {
        let key = self
            .key(self.current)
            .ok_or(CryptoError::UnknownKey(self.current))?;
        let nonce = random_bytes::<NONCE_LEN>()?;
        let mut out = Vec::with_capacity(HEADER_LEN + plaintext.len() + TAG_LEN);
        out.extend_from_slice(MAGIC);
        out.push(ENVELOPE_VERSION);
        out.extend_from_slice(&self.current.0.to_be_bytes());
        out.extend_from_slice(&*nonce);
        let ciphertext = aead_encrypt(&key.0, &nonce, &out, aad, plaintext)?;
        out.extend_from_slice(&ciphertext);
        Ok(out)
    }

    /// Decrypt an envelope with whichever retained key its header names.
    pub fn open(&self, aad: &[u8], envelope: &[u8]) -> Result<Vec<u8>, CryptoError> {
        if envelope.len() < 4 || &envelope[..3] != MAGIC {
            return Err(CryptoError::BadFormat);
        }
        if envelope[3] != ENVELOPE_VERSION {
            return Err(CryptoError::UnsupportedVersion(envelope[3]));
        }
        if envelope.len() < HEADER_LEN + TAG_LEN {
            return Err(CryptoError::BadFormat);
        }
        let mut id = [0u8; 4];
        id.copy_from_slice(&envelope[4..8]);
        let id = KeyId(u32::from_be_bytes(id));
        let key = self.key(id).ok_or(CryptoError::UnknownKey(id))?;
        let mut nonce = [0u8; NONCE_LEN];
        nonce.copy_from_slice(&envelope[8..HEADER_LEN]);
        aead_decrypt(
            &key.0,
            &nonce,
            &envelope[..HEADER_LEN],
            aad,
            &envelope[HEADER_LEN..],
        )
    }

    /// Serialise (format in the module docs). The bytes are secret; they are wiped on drop.
    pub fn to_bytes(&self) -> Zeroizing<Vec<u8>> {
        let mut out = Zeroizing::new(Vec::with_capacity(6 + self.keys.len() * 36));
        out.push(KEYRING_VERSION);
        out.extend_from_slice(&self.current.0.to_be_bytes());
        // At most 17 keys, so the count always fits a byte.
        out.push(self.keys.len() as u8);
        for (id, key) in &self.keys {
            out.extend_from_slice(&id.0.to_be_bytes());
            out.extend_from_slice(&key.0);
        }
        out
    }

    /// Parse bytes from [`Keyring::to_bytes`].
    pub fn from_bytes(bytes: &[u8]) -> Result<Keyring, CryptoError> {
        let (&version, rest) = bytes.split_first().ok_or(CryptoError::BadFormat)?;
        if version != KEYRING_VERSION {
            return Err(CryptoError::UnsupportedVersion(version));
        }
        if rest.len() < 5 {
            return Err(CryptoError::BadFormat);
        }
        let mut current = [0u8; 4];
        current.copy_from_slice(&rest[..4]);
        let current = KeyId(u32::from_be_bytes(current));
        let count = usize::from(rest[4]);
        let body = &rest[5..];
        if count == 0 || count > MAX_OLD_KEYS + 1 || body.len() != count * 36 {
            return Err(CryptoError::BadFormat);
        }
        let mut keys: Vec<(KeyId, Key)> = Vec::with_capacity(count);
        // The length check above guarantees there is no remainder.
        for chunk in body.as_chunks::<36>().0 {
            let mut id = [0u8; 4];
            id.copy_from_slice(&chunk[..4]);
            let id = KeyId(u32::from_be_bytes(id));
            if keys.last().is_some_and(|(last, _)| *last >= id) {
                return Err(CryptoError::BadFormat);
            }
            let mut key = [0u8; 32];
            key.copy_from_slice(&chunk[4..]);
            keys.push((id, Key(key)));
        }
        if !keys.iter().any(|(id, _)| *id == current) {
            return Err(CryptoError::BadFormat);
        }
        Ok(Keyring { current, keys })
    }

    /// Whether this keyring is a lawful successor of `older`: same or newer current key, and every
    /// key of `older` it still covers is present with the same bytes. Keys older than this ring's
    /// oldest may only be missing because the ring is full (rotation drops the oldest). A ring that
    /// drops or changes a key the device already holds is refused, so a forged or rolled-back ring
    /// cannot make old records unreadable.
    pub(crate) fn retains(&self, older: &Keyring) -> bool {
        if self.current < older.current {
            return false;
        }
        let Some(min) = self.keys.first().map(|(id, _)| *id) else {
            return false;
        };
        let mut dropped = false;
        for (id, key) in &older.keys {
            if *id < min {
                dropped = true;
                continue;
            }
            match self.key(*id) {
                Some(mine) if mine.0 == key.0 => {}
                _ => return false,
            }
        }
        !dropped || self.keys.len() == MAX_OLD_KEYS + 1
    }
}

/// XChaCha20-Poly1305 over `plaintext`; the AEAD AAD is `header || aad`. Returns ciphertext||tag.
pub(crate) fn aead_encrypt(
    key: &[u8; 32],
    nonce: &[u8; NONCE_LEN],
    header: &[u8],
    aad: &[u8],
    plaintext: &[u8],
) -> Result<Vec<u8>, CryptoError> {
    let cipher = XChaCha20Poly1305::new(&(*key).into());
    let full_aad = [header, aad].concat();
    cipher
        .encrypt(
            &(*nonce).into(),
            Payload {
                msg: plaintext,
                aad: &full_aad,
            },
        )
        .map_err(|_| CryptoError::BadFormat)
}

/// Inverse of [`aead_encrypt`]; any authentication failure is `WrongKey`.
pub(crate) fn aead_decrypt(
    key: &[u8; 32],
    nonce: &[u8; NONCE_LEN],
    header: &[u8],
    aad: &[u8],
    ciphertext: &[u8],
) -> Result<Vec<u8>, CryptoError> {
    let cipher = XChaCha20Poly1305::new(&(*key).into());
    let full_aad = [header, aad].concat();
    cipher
        .decrypt(
            &(*nonce).into(),
            Payload {
                msg: ciphertext,
                aad: &full_aad,
            },
        )
        .map_err(|_| CryptoError::WrongKey)
}

#[cfg(test)]
mod tests {
    use super::*;

    const AAD: &[u8] = b"peeper-sync/v1\0camera\0abc";

    fn ring() -> Keyring {
        Keyring::generate().unwrap()
    }

    #[test]
    fn seal_open_round_trip() {
        let k = ring();
        let env = k.seal(AAD, b"front door").unwrap();
        assert_eq!(k.open(AAD, &env).unwrap(), b"front door");
    }

    #[test]
    fn envelope_layout_is_documented_one() {
        let k = ring();
        let env = k.seal(AAD, b"x").unwrap();
        assert_eq!(&env[..4], b"PSE\x01");
        assert_eq!(&env[4..8], &1u32.to_be_bytes());
        assert_eq!(env.len(), 32 + 1 + 16);
    }

    #[test]
    fn two_seals_of_same_plaintext_differ() {
        let k = ring();
        assert_ne!(k.seal(AAD, b"same").unwrap(), k.seal(AAD, b"same").unwrap());
    }

    #[test]
    fn empty_plaintext_round_trips() {
        let k = ring();
        let env = k.seal(b"", b"").unwrap();
        assert_eq!(k.open(b"", &env).unwrap(), b"");
    }

    #[test]
    fn other_keyring_with_same_id_gives_wrong_key() {
        let env = ring().seal(AAD, b"secret").unwrap();
        assert_eq!(ring().open(AAD, &env), Err(CryptoError::WrongKey));
    }

    #[test]
    fn tampered_ciphertext_fails() {
        let k = ring();
        let mut env = k.seal(AAD, b"secret").unwrap();
        let last = env.len() - 1;
        env[last] ^= 1;
        assert_eq!(k.open(AAD, &env), Err(CryptoError::WrongKey));
        let mut env = k.seal(AAD, b"secret").unwrap();
        env[HEADER_LEN] ^= 1;
        assert_eq!(k.open(AAD, &env), Err(CryptoError::WrongKey));
    }

    #[test]
    fn tampered_nonce_fails() {
        let k = ring();
        let mut env = k.seal(AAD, b"secret").unwrap();
        env[10] ^= 1;
        assert_eq!(k.open(AAD, &env), Err(CryptoError::WrongKey));
    }

    #[test]
    fn tampered_key_id_fails_with_unknown_or_wrong_key() {
        let mut k = ring();
        k.rotate().unwrap();
        let mut env = k.seal(AAD, b"secret").unwrap(); // sealed under id 2
        env[7] = 1; // header now claims id 1, which is held: authentication must fail
        assert_eq!(k.open(AAD, &env), Err(CryptoError::WrongKey));
        env[7] = 9; // id 9 is not held
        assert_eq!(k.open(AAD, &env), Err(CryptoError::UnknownKey(KeyId(9))));
    }

    #[test]
    fn different_aad_fails() {
        let k = ring();
        let env = k.seal(AAD, b"secret").unwrap();
        assert_eq!(
            k.open(b"peeper-sync/v1\0camera\0other", &env),
            Err(CryptoError::WrongKey)
        );
    }

    #[test]
    fn unknown_version_is_reported() {
        let k = ring();
        let mut env = k.seal(AAD, b"secret").unwrap();
        env[3] = 2;
        assert_eq!(k.open(AAD, &env), Err(CryptoError::UnsupportedVersion(2)));
    }

    #[test]
    fn bad_magic_and_truncated_input_are_bad_format() {
        let k = ring();
        let env = k.seal(AAD, b"secret").unwrap();
        assert_eq!(k.open(AAD, &[]), Err(CryptoError::BadFormat));
        assert_eq!(k.open(AAD, b"PS"), Err(CryptoError::BadFormat));
        assert_eq!(
            k.open(AAD, &env[..HEADER_LEN + TAG_LEN - 1]),
            Err(CryptoError::BadFormat)
        );
        assert_eq!(k.open(AAD, &env[..10]), Err(CryptoError::BadFormat));
        let mut bad = env.clone();
        bad[0] = b'X';
        assert_eq!(k.open(AAD, &bad), Err(CryptoError::BadFormat));
        // Cutting the tag off a long-enough envelope is an authentication failure.
        assert_eq!(
            k.open(AAD, &env[..env.len() - 1]),
            Err(CryptoError::WrongKey)
        );
    }

    #[test]
    fn keyring_bytes_round_trip() {
        let mut k = ring();
        k.rotate().unwrap();
        let env = k.seal(AAD, b"x").unwrap();
        let back = Keyring::from_bytes(&k.to_bytes()).unwrap();
        assert_eq!(back.current_id(), KeyId(2));
        assert_eq!(back.ids(), vec![KeyId(1), KeyId(2)]);
        assert_eq!(back.open(AAD, &env).unwrap(), b"x");
    }

    #[test]
    fn keyring_from_bytes_rejects_garbage() {
        let good = ring().to_bytes();
        assert_eq!(Keyring::from_bytes(&[]).err(), Some(CryptoError::BadFormat));
        assert_eq!(
            Keyring::from_bytes(&[9]).err(),
            Some(CryptoError::UnsupportedVersion(9))
        );
        assert_eq!(
            Keyring::from_bytes(&good[..good.len() - 1]).err(),
            Some(CryptoError::BadFormat)
        );
        let mut extra = good.to_vec();
        extra.push(0);
        assert_eq!(
            Keyring::from_bytes(&extra).err(),
            Some(CryptoError::BadFormat)
        );
        let mut no_current = good.to_vec();
        no_current[4] = 7; // current id 7 is not in the list
        assert_eq!(
            Keyring::from_bytes(&no_current).err(),
            Some(CryptoError::BadFormat)
        );
        let mut zero = good.to_vec();
        zero[5] = 0; // count 0
        assert_eq!(
            Keyring::from_bytes(&zero).err(),
            Some(CryptoError::BadFormat)
        );
    }

    #[test]
    fn rotate_keeps_old_readable_and_new_current() {
        let mut k = ring();
        let old = k.seal(AAD, b"old").unwrap();
        assert_eq!(k.rotate().unwrap(), KeyId(2));
        assert_eq!(k.current_id(), KeyId(2));
        assert_eq!(k.ids(), vec![KeyId(1), KeyId(2)]);
        assert_eq!(k.open(AAD, &old).unwrap(), b"old");
        let new = k.seal(AAD, b"new").unwrap();
        assert_eq!(&new[4..8], &2u32.to_be_bytes());
    }

    #[test]
    fn rotate_caps_at_sixteen_old_keys() {
        let mut k = ring();
        let first = k.seal(AAD, b"first").unwrap();
        for _ in 0..20 {
            k.rotate().unwrap();
        }
        assert_eq!(k.current_id(), KeyId(21));
        let ids = k.ids();
        assert_eq!(ids.len(), 17);
        assert_eq!(ids[0], KeyId(5));
        assert_eq!(ids[16], KeyId(21));
        assert_eq!(k.open(AAD, &first), Err(CryptoError::UnknownKey(KeyId(1))));
    }

    #[test]
    fn retains_accepts_rotation_and_refuses_dropped_or_changed_keys() {
        let old = ring();
        assert!(old.retains(&old));
        let mut next = old.clone();
        next.rotate().unwrap();
        assert!(next.retains(&old));
        assert!(!old.retains(&next), "a rollback is refused");
        // Same id, other bytes.
        let other = ring();
        assert!(!other.retains(&old));
        // A newer ring that dropped key 1 without being full.
        let mut dropped = next.clone();
        dropped.keys.remove(0);
        assert!(!dropped.retains(&next));
        // A full ring may drop the oldest key.
        let mut full = old.clone();
        for _ in 0..16 {
            full.rotate().unwrap();
        }
        let mut rotated = full.clone();
        rotated.rotate().unwrap();
        assert_eq!(rotated.ids()[0], KeyId(2));
        assert!(rotated.retains(&full));
    }

    #[test]
    fn debug_never_shows_key_bytes() {
        assert_eq!(
            format!("{:?}", ring()),
            "Keyring { current: KeyId(1), keys: 1, .. }"
        );
    }
}
