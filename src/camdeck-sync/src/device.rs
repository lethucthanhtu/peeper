//! Device keys, the pairing code and authenticated keyring wrapping.
//!
//! # Wrapped keyring v2
//!
//! ```text
//! offset  size  field
//! 0       3     magic  b"PSW"
//! 3       1     version (2)
//! 4       1     mode: 1 = sender device key, 2 = pre-shared key (recovery)
//! 5       32    sender X25519 public key (all zero in mode 2)
//! 37      8     epoch (u64 BE)
//! 45      32    ephemeral X25519 public key
//! 77      24    random XChaCha20 nonce
//! 101     n+16  ciphertext || tag of the payload
//! ```
//!
//! The sender makes a fresh ephemeral X25519 key. The wrapping key is HKDF-SHA256 with
//! `ikm = DH(ephemeral, recipient) || auth`, `salt = ephemeral public || recipient public ||
//! sender public` and `info = "peeper-sync/v2 keyring-wrap"`. In mode 1 `auth` is
//! `DH(sender static, recipient)`, so only the holder of the sender's secret key (or the recipient)
//! can make a wrap that opens; the recipient checks the sender against the keys it trusts. In mode
//! 2 `auth` is a 32-byte pre-shared key known to the account's devices and derived from the
//! recovery code. The AEAD associated data is the 101 header bytes followed by a caller context
//! that names the recipient slot, so a wrap cannot be moved to another slot or have its epoch
//! changed. A directory that stores wrapped keyrings sees ciphertext only and cannot forge one.

use std::fmt;

use hkdf::Hkdf;
use sha2::{Digest, Sha256};
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::Zeroizing;

use crate::error::CryptoError;
use crate::keyring::{aead_decrypt, aead_encrypt};
use crate::util::{encode, random_bytes};

const WRAP_MAGIC: &[u8; 3] = b"PSW";
const WRAP_VERSION: u8 = 2;
const MODE_DEVICE: u8 = 1;
const MODE_PSK: u8 = 2;
const WRAP_HEADER_LEN: usize = 3 + 1 + 1 + 32 + 8 + 32 + 24;
const TAG_LEN: usize = 16;
const WRAP_INFO: &[u8] = b"peeper-sync/v2 keyring-wrap";
const PAIR_DOMAIN: &[u8] = b"peeper-pair/v2";
const COMMIT_DOMAIN: &[u8] = b"peeper-pair/v2 commit";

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

    /// X25519 with `other`; a low-order `other` (all-zero result) is `err`.
    fn agree(
        &self,
        other: &[u8; 32],
        err: CryptoError,
    ) -> Result<Zeroizing<[u8; 32]>, CryptoError> {
        let shared = self.0.diffie_hellman(&PublicKey::from(*other));
        if !shared.was_contributory() {
            return Err(err);
        }
        Ok(Zeroizing::new(*shared.as_bytes()))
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

/// What the new device posts before it learns anything from the approver:
/// `SHA-256("peeper-pair/v2 commit" || nonce)`. It reveals `nonce` only after the approver's
/// public key and nonce are fixed, so neither side can grind the pairing code.
pub fn pair_commit(nonce: &[u8; 16]) -> [u8; 32] {
    Sha256::new()
        .chain_update(COMMIT_DOMAIN)
        .chain_update(nonce)
        .finalize()
        .into()
}

/// Code both devices show while pairing: 16 Crockford base32 characters (80 bits) of
/// `SHA-256("peeper-pair/v2" || approver public || requester public || requester nonce ||
/// approver nonce)`, written `XXXX-XXXX-XXXX-XXXX`. It commits to both public keys and to fresh
/// nonces from both sides; with the commitment from [`pair_commit`] a directory in the middle gets
/// one guess with chance 2^-80 per pairing attempt.
pub fn pairing_sas(
    approver: &DevicePublic,
    requester: &DevicePublic,
    requester_nonce: &[u8; 16],
    approver_nonce: &[u8; 16],
) -> String {
    let digest = Sha256::new()
        .chain_update(PAIR_DOMAIN)
        .chain_update(approver.0)
        .chain_update(requester.0)
        .chain_update(requester_nonce)
        .chain_update(approver_nonce)
        .finalize();
    let chars = encode(&digest[..10]);
    format!(
        "{}-{}-{}-{}",
        &chars[..4],
        &chars[4..8],
        &chars[8..12],
        &chars[12..]
    )
}

/// A payload encrypted for one recipient key (format in the module docs). Ciphertext, not secret.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct WrappedKeyring(pub Vec<u8>);

/// How the sender proves who made a wrap.
pub enum WrapAuth<'a> {
    /// The sender's static device key (mode 1).
    Device(&'a DeviceSecret),
    /// A 32-byte key shared by the account's devices and the recovery code holder (mode 2).
    Psk(&'a [u8; 32]),
}

/// Which senders the recipient accepts.
pub enum WrapCheck<'a> {
    /// Mode 1 wraps from one of these public keys.
    Devices(&'a [DevicePublic]),
    /// Mode 2 wraps made with this pre-shared key.
    Psk(&'a [u8; 32]),
}

/// A successfully opened wrap.
pub struct Opened {
    /// The authenticated sender (`None` for a pre-shared-key wrap).
    pub sender: Option<DevicePublic>,
    /// The authenticated epoch from the header.
    pub epoch: u64,
    /// The decrypted payload, wiped on drop.
    pub payload: Zeroizing<Vec<u8>>,
}

fn wrap_key(
    shared: &[u8; 32],
    auth: &[u8; 32],
    eph_public: &[u8; 32],
    recipient: &[u8; 32],
    sender: &[u8; 32],
) -> Result<Zeroizing<[u8; 32]>, CryptoError> {
    let mut ikm = Zeroizing::new([0u8; 64]);
    ikm[..32].copy_from_slice(shared);
    ikm[32..].copy_from_slice(auth);
    let mut salt = [0u8; 96];
    salt[..32].copy_from_slice(eph_public);
    salt[32..64].copy_from_slice(recipient);
    salt[64..].copy_from_slice(sender);
    let mut key = Zeroizing::new([0u8; 32]);
    Hkdf::<Sha256>::new(Some(&salt), &ikm[..])
        .expand(WRAP_INFO, &mut key[..])
        .map_err(|_| CryptoError::BadFormat)?;
    Ok(key)
}

/// Encrypt `payload` so that only the owner of `recipient`'s secret key can read it, authenticated
/// by `auth`. `epoch` and `context` are bound into the associated data; the recipient must pass the
/// same `context` to [`open_from`].
pub fn seal_to(
    recipient: &DevicePublic,
    auth: WrapAuth<'_>,
    epoch: u64,
    context: &[u8],
    payload: &[u8],
) -> Result<WrappedKeyring, CryptoError> {
    let eph = DeviceSecret::generate()?;
    let eph_public = eph.public().0;
    // A low-order recipient key would give an all-zero secret that anyone can compute.
    let shared = eph.agree(&recipient.0, CryptoError::BadFormat)?;
    let (mode, sender, auth_ikm) = match auth {
        WrapAuth::Device(secret) => (
            MODE_DEVICE,
            secret.public().0,
            secret.agree(&recipient.0, CryptoError::BadFormat)?,
        ),
        WrapAuth::Psk(psk) => (MODE_PSK, [0u8; 32], Zeroizing::new(*psk)),
    };
    let key = wrap_key(&shared, &auth_ikm, &eph_public, &recipient.0, &sender)?;
    let nonce = random_bytes::<24>()?;
    let mut out = Vec::with_capacity(WRAP_HEADER_LEN + payload.len() + TAG_LEN);
    out.extend_from_slice(WRAP_MAGIC);
    out.push(WRAP_VERSION);
    out.push(mode);
    out.extend_from_slice(&sender);
    out.extend_from_slice(&epoch.to_be_bytes());
    out.extend_from_slice(&eph_public);
    out.extend_from_slice(&*nonce);
    let ciphertext = aead_encrypt(&key, &nonce, &out, context, payload)?;
    out.extend_from_slice(&ciphertext);
    Ok(WrappedKeyring(out))
}

/// Decrypt a wrap made for this device and check its sender against `check`. A sender outside
/// `check` (or the other mode) is `UntrustedSender`; another recipient, a forged sender, a changed
/// header or another `context` is `WrongKey`.
pub fn open_from(
    secret: &DeviceSecret,
    wrapped: &WrappedKeyring,
    check: WrapCheck<'_>,
    context: &[u8],
) -> Result<Opened, CryptoError> {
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
    let mode = data[4];
    let mut sender = [0u8; 32];
    sender.copy_from_slice(&data[5..37]);
    let mut epoch = [0u8; 8];
    epoch.copy_from_slice(&data[37..45]);
    let epoch = u64::from_be_bytes(epoch);
    let mut eph_public = [0u8; 32];
    eph_public.copy_from_slice(&data[45..77]);
    let mut nonce = [0u8; 24];
    nonce.copy_from_slice(&data[77..WRAP_HEADER_LEN]);
    let auth_ikm = match (mode, check) {
        (MODE_DEVICE, WrapCheck::Devices(allowed)) => {
            if !allowed.iter().any(|p| p.0 == sender) {
                return Err(CryptoError::UntrustedSender);
            }
            secret.agree(&sender, CryptoError::WrongKey)?
        }
        (MODE_PSK, WrapCheck::Psk(psk)) => {
            if sender != [0u8; 32] {
                return Err(CryptoError::BadFormat);
            }
            Zeroizing::new(*psk)
        }
        (MODE_DEVICE | MODE_PSK, _) => return Err(CryptoError::UntrustedSender),
        _ => return Err(CryptoError::BadFormat),
    };
    let shared = secret.agree(&eph_public, CryptoError::WrongKey)?;
    let key = wrap_key(&shared, &auth_ikm, &eph_public, &secret.public().0, &sender)?;
    let payload = Zeroizing::new(aead_decrypt(
        &key,
        &nonce,
        &data[..WRAP_HEADER_LEN],
        context,
        &data[WRAP_HEADER_LEN..],
    )?);
    Ok(Opened {
        sender: (mode == MODE_DEVICE).then_some(DevicePublic(sender)),
        epoch,
        payload,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key() -> DeviceSecret {
        DeviceSecret::generate().unwrap()
    }

    #[test]
    fn device_secret_round_trips_and_derives_stable_public() {
        let s = key();
        let back = DeviceSecret::from_bytes(&*s.to_bytes()).unwrap();
        assert_eq!(s.public(), back.public());
        assert_ne!(s.public(), key().public());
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
    fn pairing_sas_is_deterministic_formatted_and_80_bits() {
        let (a, b) = (key().public(), key().public());
        let code = pairing_sas(&a, &b, &[1; 16], &[2; 16]);
        assert_eq!(code, pairing_sas(&a, &b, &[1; 16], &[2; 16]));
        assert_eq!(code.len(), 19);
        let groups: Vec<&str> = code.split('-').collect();
        assert_eq!(groups.len(), 4);
        assert!(groups.iter().all(|g| g.len() == 4));
        assert!(
            code.chars()
                .filter(|c| *c != '-')
                .all(|c| "0123456789ABCDEFGHJKMNPQRSTVWXYZ".contains(c))
        );
    }

    #[test]
    fn pairing_sas_commits_to_both_keys_and_both_nonces() {
        let (a, b) = (key().public(), key().public());
        let base = pairing_sas(&a, &b, &[1; 16], &[2; 16]);
        // A second requester key with the same nonces gives another code.
        assert_ne!(base, pairing_sas(&a, &key().public(), &[1; 16], &[2; 16]));
        // Another approver key.
        assert_ne!(base, pairing_sas(&key().public(), &b, &[1; 16], &[2; 16]));
        // Another nonce on either side.
        assert_ne!(base, pairing_sas(&a, &b, &[3; 16], &[2; 16]));
        assert_ne!(base, pairing_sas(&a, &b, &[1; 16], &[3; 16]));
        // Swapped roles.
        assert_ne!(base, pairing_sas(&b, &a, &[1; 16], &[2; 16]));
    }

    #[test]
    fn pairing_sas_resists_a_second_preimage_with_the_commitment_fixed() {
        // The requester committed to its nonce, so the commitment pins that nonce: another nonce
        // does not open it. A directory in the middle then picks its own key and nonce, and none
        // of its tries gives the honest code, nor does a swapped requester key or nonce.
        let (approver, requester) = (key().public(), key().public());
        let (nonce, approver_nonce) = ([5; 16], [6; 16]);
        let commit = pair_commit(&nonce);
        assert_ne!(commit, pair_commit(&[7; 16]));
        let honest = pairing_sas(&approver, &requester, &nonce, &approver_nonce);
        for i in 0..512u16 {
            let mut n = [0u8; 16];
            n[..2].copy_from_slice(&i.to_le_bytes());
            let evil = key().public();
            assert_ne!(honest, pairing_sas(&evil, &requester, &nonce, &n));
            assert_ne!(
                honest,
                pairing_sas(&evil, &requester, &nonce, &approver_nonce)
            );
            assert_ne!(
                honest,
                pairing_sas(&approver, &evil, &nonce, &approver_nonce)
            );
            assert_ne!(honest, pairing_sas(&approver, &requester, &nonce, &n));
            let mut m = nonce;
            m[15] ^= (i as u8) | 1;
            assert_ne!(pair_commit(&m), commit);
            assert_ne!(
                honest,
                pairing_sas(&approver, &requester, &m, &approver_nonce)
            );
        }
    }

    #[test]
    fn pairing_sas_known_vector() {
        let digest = Sha256::new()
            .chain_update(b"peeper-pair/v2")
            .chain_update([0u8; 32])
            .chain_update([1u8; 32])
            .chain_update([2u8; 16])
            .chain_update([3u8; 16])
            .finalize();
        let e = encode(&digest[..10]);
        let code = pairing_sas(
            &DevicePublic([0; 32]),
            &DevicePublic([1; 32]),
            &[2; 16],
            &[3; 16],
        );
        assert_eq!(
            code,
            format!("{}-{}-{}-{}", &e[..4], &e[4..8], &e[8..12], &e[12..])
        );
    }

    #[test]
    fn pair_commit_binds_the_nonce() {
        assert_eq!(pair_commit(&[1; 16]), pair_commit(&[1; 16]));
        assert_ne!(pair_commit(&[1; 16]), pair_commit(&[2; 16]));
    }

    #[test]
    fn device_wrap_round_trip_reports_sender_and_epoch() {
        let (sender, recipient) = (key(), key());
        let w = seal_to(
            &recipient.public(),
            WrapAuth::Device(&sender),
            7,
            b"ctx",
            b"hello",
        )
        .unwrap();
        let opened = open_from(
            &recipient,
            &w,
            WrapCheck::Devices(&[sender.public()]),
            b"ctx",
        )
        .unwrap();
        assert_eq!(opened.sender, Some(sender.public()));
        assert_eq!(opened.epoch, 7);
        assert_eq!(&opened.payload[..], b"hello");
    }

    #[test]
    fn self_wrap_round_trip() {
        let me = key();
        let w = seal_to(&me.public(), WrapAuth::Device(&me), 1, b"c", b"x").unwrap();
        assert!(open_from(&me, &w, WrapCheck::Devices(&[me.public()]), b"c").is_ok());
    }

    #[test]
    fn psk_wrap_round_trip_and_wrong_psk_fails() {
        let recipient = key();
        let w = seal_to(&recipient.public(), WrapAuth::Psk(&[9; 32]), 3, b"c", b"x").unwrap();
        let opened = open_from(&recipient, &w, WrapCheck::Psk(&[9; 32]), b"c").unwrap();
        assert_eq!(opened.sender, None);
        assert_eq!(opened.epoch, 3);
        assert_eq!(
            open_from(&recipient, &w, WrapCheck::Psk(&[8; 32]), b"c").err(),
            Some(CryptoError::WrongKey)
        );
    }

    #[test]
    fn wrap_from_an_untrusted_sender_is_refused() {
        let (sender, recipient, stranger) = (key(), key(), key());
        let w = seal_to(
            &recipient.public(),
            WrapAuth::Device(&stranger),
            1,
            b"c",
            b"x",
        )
        .unwrap();
        assert_eq!(
            open_from(&recipient, &w, WrapCheck::Devices(&[sender.public()]), b"c").err(),
            Some(CryptoError::UntrustedSender)
        );
        // A PSK wrap where a device wrap is expected, and the other way round.
        let psk = seal_to(&recipient.public(), WrapAuth::Psk(&[1; 32]), 1, b"c", b"x").unwrap();
        assert_eq!(
            open_from(
                &recipient,
                &psk,
                WrapCheck::Devices(&[sender.public()]),
                b"c"
            )
            .err(),
            Some(CryptoError::UntrustedSender)
        );
        assert_eq!(
            open_from(&recipient, &w, WrapCheck::Psk(&[1; 32]), b"c").err(),
            Some(CryptoError::UntrustedSender)
        );
    }

    #[test]
    fn forged_sender_field_fails_authentication() {
        // A forger who knows only the trusted sender's public key writes it into the header.
        let (trusted, recipient, forger) = (key(), key(), key());
        let mut w = seal_to(
            &recipient.public(),
            WrapAuth::Device(&forger),
            1,
            b"c",
            b"x",
        )
        .unwrap();
        w.0[5..37].copy_from_slice(&trusted.public().0);
        assert_eq!(
            open_from(
                &recipient,
                &w,
                WrapCheck::Devices(&[trusted.public()]),
                b"c"
            )
            .err(),
            Some(CryptoError::WrongKey)
        );
    }

    #[test]
    fn wrapping_twice_gives_different_ciphertext() {
        let (s, r) = (key(), key());
        assert_ne!(
            seal_to(&r.public(), WrapAuth::Device(&s), 1, b"", b"k").unwrap(),
            seal_to(&r.public(), WrapAuth::Device(&s), 1, b"", b"k").unwrap()
        );
    }

    #[test]
    fn wrong_device_or_context_cannot_unwrap() {
        let (s, device, other) = (key(), key(), key());
        let w = seal_to(&device.public(), WrapAuth::Device(&s), 1, b"c", b"k").unwrap();
        let allowed = [s.public()];
        assert_eq!(
            open_from(&other, &w, WrapCheck::Devices(&allowed), b"c").err(),
            Some(CryptoError::WrongKey)
        );
        assert_eq!(
            open_from(&device, &w, WrapCheck::Devices(&allowed), b"d").err(),
            Some(CryptoError::WrongKey)
        );
    }

    #[test]
    fn tampered_epoch_header_or_ciphertext_is_rejected() {
        let (s, device) = (key(), key());
        let good = seal_to(&device.public(), WrapAuth::Device(&s), 5, b"c", b"k").unwrap();
        let allowed = [s.public()];
        for index in [40, 50, 80, WRAP_HEADER_LEN + 1, good.0.len() - 1] {
            let mut bad = good.clone();
            bad.0[index] ^= 1;
            assert_eq!(
                open_from(&device, &bad, WrapCheck::Devices(&allowed), b"c").err(),
                Some(CryptoError::WrongKey),
                "byte {index}"
            );
        }
        let short = WrappedKeyring(good.0[..WRAP_HEADER_LEN].to_vec());
        assert_eq!(
            open_from(&device, &short, WrapCheck::Devices(&allowed), b"c").err(),
            Some(CryptoError::BadFormat)
        );
        let mut version = good.clone();
        version.0[3] = 7;
        assert_eq!(
            open_from(&device, &version, WrapCheck::Devices(&allowed), b"c").err(),
            Some(CryptoError::UnsupportedVersion(7))
        );
        let mut mode = good.clone();
        mode.0[4] = 9;
        assert_eq!(
            open_from(&device, &mode, WrapCheck::Devices(&allowed), b"c").err(),
            Some(CryptoError::BadFormat)
        );
        assert_eq!(
            open_from(
                &device,
                &WrappedKeyring(vec![]),
                WrapCheck::Devices(&allowed),
                b"c"
            )
            .err(),
            Some(CryptoError::BadFormat)
        );
    }

    #[test]
    fn low_order_recipient_or_sender_key_is_refused() {
        let s = key();
        assert_eq!(
            seal_to(&DevicePublic([0; 32]), WrapAuth::Device(&s), 1, b"", b"k").err(),
            Some(CryptoError::BadFormat)
        );
        assert_eq!(
            seal_to(
                &DevicePublic([0; 32]),
                WrapAuth::Psk(&[1; 32]),
                1,
                b"",
                b"k"
            )
            .err(),
            Some(CryptoError::BadFormat)
        );
        // A header naming a low-order sender that the recipient (wrongly) trusts still fails.
        let device = key();
        let mut w = seal_to(&device.public(), WrapAuth::Device(&s), 1, b"", b"k").unwrap();
        w.0[5..37].copy_from_slice(&[0; 32]);
        assert_eq!(
            open_from(
                &device,
                &w,
                WrapCheck::Devices(&[DevicePublic([0; 32])]),
                b""
            )
            .err(),
            Some(CryptoError::WrongKey)
        );
    }
}
