//! Account key management: which device holds the keyring, how a new device gets it, and how the
//! account is recovered. Pure logic over two seams, so it runs against in-memory doubles in tests.
//!
//! - [`KeyDirectory`] is the server side. It sees public keys, pairing commitments and wrapped
//!   (encrypted, sender-authenticated) bundles, never a plain key. It is trusted for availability
//!   and for the device list, not for confidentiality or integrity of keys.
//! - [`LocalKeyStore`] is this device's secret store (Credential Manager, Android Keystore, iOS
//!   Keychain). It holds the device secret key, the account bundle and a few public pins.
//!
//! # The bundle
//!
//! What devices share is a *bundle*: the generation epoch, the account signing key `A` (an X25519
//! key that authenticates rotations), the recovery authentication key, and the [`Keyring`]. Each
//! wrap carries the bundle in its payload and the epoch in its authenticated header; the epoch
//! inside must equal the one in the header.
//!
//! # Epoch and compare-and-swap
//!
//! The directory keeps an account epoch. Every write is one [`KeyDirectory::commit`] that names
//! the epoch the writer read; the directory refuses it with `Conflict` if another write came
//! first, and otherwise applies all of it and bumps the epoch. A rotation makes a bundle whose
//! epoch is the new directory epoch. A device adopts a wrapped bundle only if its epoch is newer
//! than the one it holds, it is sent by the bundle's account key `A`, and its keyring keeps every
//! key the device already has. So the directory can neither forge, replay nor shrink a keyring.
//!
//! # Flows
//!
//! - First device: [`KeyService::first_setup`] makes the bundle, wraps it for this device and for
//!   a fresh recovery code, and returns the code once.
//! - New device: [`KeyService::request_approval`] posts its public key and a commitment to a fresh
//!   nonce. An old device's [`KeyService::pending`] answers with its own public key and nonce; the
//!   new device then pins that answer and reveals its nonce. Both now show the same
//!   [`pairing_sas`] code, which commits to both public keys and both nonces. After the user
//!   compares them, [`KeyService::approve`] wraps the bundle for the new device, signed with the
//!   approver's device key. The new device accepts it in [`KeyService::state`] only from the pinned
//!   approver.
//! - No old device left: [`KeyService::recover`] with the recovery code.
//! - Removing a device: [`KeyService::remove_device`] rotates the keyring and the account key and
//!   re-wraps for every remaining device and the recovery recipient in one commit. The removed
//!   device keeps only old keys.
//!
//! Call [`KeyService::state`] on start and on every sync round: it also picks up a bundle that
//! another device rotated. [`KeyService::keyring`] is local and makes no network call.

use zeroize::Zeroizing;

use crate::device::{
    DevicePublic, DeviceSecret, WrapAuth, WrapCheck, WrappedKeyring, open_from, pair_commit,
    pairing_sas, seal_to,
};
use crate::error::CryptoError;
use crate::keyring::Keyring;
use crate::recovery::{
    KdfParams, RecoveryCode, RecoveryRecipient, recovery_secret, recovery_setup,
};
use crate::util::random_bytes;

/// Name under which the device secret key is kept in the [`LocalKeyStore`].
pub const DEVICE_SECRET_NAME: &str = "sync/device-key";
/// Name under which the account bundle (epoch, account key, recovery auth key, keyring) is kept.
pub const KEYRING_NAME: &str = "sync/keyring";
/// Public pin of the newest bundle this device has held: its account key, its epoch and the key
/// that signed the wrap it came in. Survives sign-out, so a rolled-back or forged wrap cannot be
/// restored afterwards.
pub const ACCOUNT_PIN_NAME: &str = "sync/account-pin";
/// The new device's pairing nonce while it waits for approval.
pub const PAIR_NONCE_NAME: &str = "sync/pair-nonce";
/// The approver the new device pinned (public key and nonce) before revealing its nonce.
pub const PAIR_APPROVER_NAME: &str = "sync/pair-approver";
/// The user's confirmation on the new device that its code matches the approver's: the pinned
/// approver key, the approver nonce and this device's nonce it was given for.
pub const PAIR_CONFIRMED_NAME: &str = "sync/pair-confirmed";
/// Prefix of the approver's nonce per pending device.
const PAIR_RESPONSE_PREFIX: &str = "sync/pair-resp/";

const BUNDLE_VERSION: u8 = 1;
const BUNDLE_HEADER_LEN: usize = 1 + 8 + 32 + 32;

/// Stable id of one device in the account (chosen by the app, for example a random UUID).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DeviceId(pub String);

/// A device as the directory knows it. Public data only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceInfo {
    /// Stable id.
    pub id: DeviceId,
    /// Name the user gave it, shown in the device list. Untrusted: sanitize before showing.
    pub name: String,
    /// The device's X25519 public key.
    pub public: DevicePublic,
}

/// An approving device's answer to a pairing request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairResponse {
    /// The device that answered.
    pub approver: DeviceId,
    /// Its public key; the new device accepts the wrapped bundle only from this key.
    pub public: DevicePublic,
    /// Its fresh nonce.
    pub nonce: [u8; 16],
}

/// A pairing request as the directory stores it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalRequest {
    /// The device that asked.
    pub device: DeviceInfo,
    /// [`pair_commit`] of the new device's nonce.
    pub commit: [u8; 32],
    /// The approver's answer, set once.
    pub response: Option<PairResponse>,
    /// The new device's nonce, revealed once after the response.
    pub reveal: Option<[u8; 16]>,
}

/// A pending device as [`KeyService::pending`] shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingApproval {
    /// The device that asked.
    pub device: DeviceInfo,
    /// The code to compare with the new device, once both nonces are known.
    pub code: Option<String>,
}

/// One atomic change to the directory. See [`KeyDirectory::commit`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Commit {
    /// Register (or replace) a device and clear its pending request.
    pub add: Option<DeviceInfo>,
    /// Remove a device, its wrap and its pending request. Unknown is `NotFound`.
    pub remove: Option<DeviceId>,
    /// Wrapped bundles to store, replacing any previous wrap of that device.
    pub wraps: Vec<(DeviceId, WrappedKeyring)>,
    /// Replace the recovery recipient and its wrap.
    pub recovery: Option<(RecoveryRecipient, WrappedKeyring)>,
}

/// Directory failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum DirError {
    /// The directory could not be reached.
    #[error("key directory unreachable")]
    Network,
    /// The device or request does not exist (or the request expired).
    #[error("not found in the key directory")]
    NotFound,
    /// Another write came first (epoch moved), or a single-use field was already set.
    #[error("the key directory changed; try again")]
    Conflict,
    /// Too many pairing requests; try later.
    #[error("too many requests to the key directory")]
    Limited,
}

/// The server side of key management.
///
/// Contract for a backend (see ADR-0051):
/// - `commit` is all or nothing and compare-and-swap on the epoch.
/// - A pairing request lives at most 10 minutes; expired requests are not listed and answer
///   `NotFound`. `respond` and `reveal` are single use (`Conflict` when already set), and `reveal`
///   before `respond` is `Conflict`. At most 10 requests per account per hour (`Limited`).
pub trait KeyDirectory: Send + Sync {
    /// The account epoch; 0 before the first commit.
    fn epoch(&self) -> Result<u64, DirError>;
    /// All approved devices.
    fn devices(&self) -> Result<Vec<DeviceInfo>, DirError>;
    /// The bundle wrapped for a device, if any.
    fn wrapped_for(&self, id: &DeviceId) -> Result<Option<WrappedKeyring>, DirError>;
    /// The recovery recipient and the bundle wrapped for it, if any.
    fn recovery(&self) -> Result<Option<(RecoveryRecipient, WrappedKeyring)>, DirError>;
    /// True once any device or recovery wrap exists.
    fn has_account_key(&self) -> Result<bool, DirError>;
    /// Apply `c` if the epoch is still `expected`, bump the epoch and return the new one;
    /// otherwise `Conflict` and nothing changes.
    fn commit(&self, expected: u64, c: Commit) -> Result<u64, DirError>;
    /// Ask for approval with a commitment to a fresh nonce; replaces this device's request.
    fn request_approval(&self, d: DeviceInfo, commit: [u8; 32]) -> Result<(), DirError>;
    /// Live pairing requests.
    fn pending(&self) -> Result<Vec<ApprovalRequest>, DirError>;
    /// Store an approver's answer (single use).
    fn respond(&self, id: &DeviceId, r: PairResponse) -> Result<(), DirError>;
    /// Store the new device's revealed nonce (single use, after a response).
    fn reveal(&self, id: &DeviceId, nonce: [u8; 16]) -> Result<(), DirError>;
    /// Drop a pending request.
    fn deny(&self, id: &DeviceId) -> Result<(), DirError>;
}

/// This device's secret store.
pub trait LocalKeyStore: Send + Sync {
    /// The bytes saved under `name`: `Ok(None)` if there are none, `Err` if the store failed (a
    /// failure must never be read as "nothing saved").
    fn load(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, KeyError>;
    /// Save bytes under `name`, replacing any previous value.
    fn save(&self, name: &str, bytes: &[u8]) -> Result<(), KeyError>;
    /// Delete `name`; a missing entry is not an error.
    fn delete(&self, name: &str);
}

/// Where this device stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyState {
    /// This device holds the keyring.
    Ready,
    /// The account has no key yet: run [`KeyService::first_setup`].
    NeedsSetup,
    /// This device asked for approval.
    AwaitingApproval {
        /// The code to compare on the approving device, once an old device answered.
        code: Option<String>,
        /// The user confirmed on this device that the code matches the approver's
        /// ([`KeyService::confirm_pairing`]). Until then no wrap from the approver is accepted.
        confirmed: bool,
    },
    /// The account has a key but this device has none and has not asked: approve or recover.
    Locked,
}

/// Key management failures.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum KeyError {
    /// Crypto layer failure.
    #[error("crypto: {0}")]
    Crypto(#[from] CryptoError),
    /// Directory failure.
    #[error("directory: {0}")]
    Dir(#[from] DirError),
    /// The local secret store failed.
    #[error("local secret store failed")]
    Store,
    /// This device has no keyring yet.
    #[error("this device has no account key")]
    NotReady,
    /// The only device cannot be removed.
    #[error("cannot remove the last device")]
    LastDevice,
    /// The account (or this device) already has a key.
    #[error("the account already has a key")]
    AlreadySetUp,
    /// The pairing code cannot be shown yet (the new device has not revealed its nonce).
    #[error("pairing is not ready")]
    PairingNotReady,
    /// The directory served an older key state than this device has seen.
    #[error("the key directory went back in time")]
    Rollback,
    /// A pairing request names a device id the account already has.
    #[error("a device with this id is already on the account")]
    DeviceExists,
}

/// What every device of the account shares. Never leaves a device unwrapped.
struct Bundle {
    epoch: u64,
    account: DeviceSecret,
    rec_auth: Zeroizing<[u8; 32]>,
    ring: Keyring,
}

impl Bundle {
    fn to_bytes(&self) -> Zeroizing<Vec<u8>> {
        let ring = self.ring.to_bytes();
        let mut out = Zeroizing::new(Vec::with_capacity(BUNDLE_HEADER_LEN + ring.len()));
        out.push(BUNDLE_VERSION);
        out.extend_from_slice(&self.epoch.to_be_bytes());
        out.extend_from_slice(&*self.account.to_bytes());
        out.extend_from_slice(&*self.rec_auth);
        out.extend_from_slice(&ring);
        out
    }

    fn from_bytes(bytes: &[u8]) -> Result<Bundle, CryptoError> {
        let Some(&version) = bytes.first() else {
            return Err(CryptoError::BadFormat);
        };
        if version != BUNDLE_VERSION {
            return Err(CryptoError::UnsupportedVersion(version));
        }
        if bytes.len() <= BUNDLE_HEADER_LEN {
            return Err(CryptoError::BadFormat);
        }
        let mut epoch = [0u8; 8];
        epoch.copy_from_slice(&bytes[1..9]);
        let mut rec_auth = Zeroizing::new([0u8; 32]);
        rec_auth.copy_from_slice(&bytes[41..73]);
        Ok(Bundle {
            epoch: u64::from_be_bytes(epoch),
            account: DeviceSecret::from_bytes(&bytes[9..41])?,
            rec_auth,
            ring: Keyring::from_bytes(&bytes[BUNDLE_HEADER_LEN..])?,
        })
    }

    /// The successor for a rotation committed at `dir_epoch`: new keyring key, new account key.
    fn rotated(&self, dir_epoch: u64, rec_auth: Zeroizing<[u8; 32]>) -> Result<Bundle, KeyError> {
        let mut ring = self.ring.clone();
        ring.rotate()?;
        Ok(Bundle {
            epoch: dir_epoch.checked_add(1).ok_or(KeyError::Rollback)?,
            account: DeviceSecret::generate()?,
            rec_auth,
            ring,
        })
    }
}

/// What a device remembers about the newest bundle it held.
struct Pin {
    account: DevicePublic,
    epoch: u64,
    signer: DevicePublic,
}

fn device_context(id: &DeviceId) -> Vec<u8> {
    let mut c = b"device:".to_vec();
    c.extend_from_slice(id.0.as_bytes());
    c
}

fn recovery_context(r: &RecoveryRecipient) -> Vec<u8> {
    let mut c = b"recovery:".to_vec();
    c.extend_from_slice(&r.to_bytes());
    c
}

fn response_name(id: &DeviceId) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(id.0.as_bytes());
    let mut name = String::from(PAIR_RESPONSE_PREFIX);
    for b in &digest[..8] {
        name.push_str(&format!("{b:02x}"));
    }
    name
}

fn array<const N: usize>(bytes: &[u8]) -> Option<[u8; N]> {
    bytes.try_into().ok()
}

/// Ignore `Conflict` (a single-use field another call already set).
fn tolerate_conflict(r: Result<(), DirError>) -> Result<(), DirError> {
    match r {
        Err(DirError::Conflict) => Ok(()),
        other => other,
    }
}

/// Key management for one device.
pub struct KeyService<'a> {
    dir: &'a dyn KeyDirectory,
    store: &'a dyn LocalKeyStore,
    me: DeviceId,
    name: String,
}

impl<'a> KeyService<'a> {
    /// A service for the device `me`, shown as `name` in the device list.
    pub fn new(
        dir: &'a dyn KeyDirectory,
        store: &'a dyn LocalKeyStore,
        me: DeviceId,
        name: String,
    ) -> KeyService<'a> {
        KeyService {
            dir,
            store,
            me,
            name,
        }
    }

    fn existing_secret(&self) -> Result<Option<DeviceSecret>, KeyError> {
        match self.store.load(DEVICE_SECRET_NAME)? {
            Some(bytes) => Ok(Some(DeviceSecret::from_bytes(&bytes)?)),
            None => Ok(None),
        }
    }

    fn secret(&self) -> Result<DeviceSecret, KeyError> {
        if let Some(secret) = self.existing_secret()? {
            return Ok(secret);
        }
        let secret = DeviceSecret::generate()?;
        self.store.save(DEVICE_SECRET_NAME, &*secret.to_bytes())?;
        Ok(secret)
    }

    fn info(&self, secret: &DeviceSecret) -> DeviceInfo {
        DeviceInfo {
            id: self.me.clone(),
            name: self.name.clone(),
            public: secret.public(),
        }
    }

    fn bundle(&self) -> Result<Option<Bundle>, KeyError> {
        match self.store.load(KEYRING_NAME)? {
            Some(bytes) => Ok(Some(Bundle::from_bytes(&bytes)?)),
            None => Ok(None),
        }
    }

    /// Save the bundle, then pin its account key, its epoch and `signer`, the key that signed the
    /// wrap waiting for this device (the pin only moves forward).
    fn save_bundle(&self, bundle: &Bundle, signer: &DevicePublic) -> Result<(), KeyError> {
        self.store.save(KEYRING_NAME, &bundle.to_bytes())?;
        if self.pin()?.is_none_or(|p| p.epoch <= bundle.epoch) {
            let mut pin = bundle.account.public().0.to_vec();
            pin.extend_from_slice(&bundle.epoch.to_be_bytes());
            pin.extend_from_slice(&signer.0);
            self.store.save(ACCOUNT_PIN_NAME, &pin)?;
        }
        Ok(())
    }

    /// The pin, if this device ever held a bundle.
    fn pin(&self) -> Result<Option<Pin>, KeyError> {
        let Some(bytes) = self.store.load(ACCOUNT_PIN_NAME)? else {
            return Ok(None);
        };
        let (Some(account), Some(epoch), Some(signer)) = (
            bytes.get(..32).and_then(array::<32>),
            bytes.get(32..40).and_then(array::<8>),
            bytes.get(40..).and_then(array::<32>),
        ) else {
            return Err(CryptoError::BadFormat.into());
        };
        Ok(Some(Pin {
            account: DevicePublic(account),
            epoch: u64::from_be_bytes(epoch),
            signer: DevicePublic(signer),
        }))
    }

    /// Open a wrapped bundle and check that its inner epoch matches the authenticated header.
    fn open_bundle(
        &self,
        secret: &DeviceSecret,
        wrapped: &WrappedKeyring,
        check: WrapCheck<'_>,
        context: &[u8],
    ) -> Result<Bundle, KeyError> {
        let opened = open_from(secret, wrapped, check, context)?;
        let bundle = Bundle::from_bytes(&opened.payload)?;
        if bundle.epoch != opened.epoch {
            return Err(CryptoError::BadFormat.into());
        }
        Ok(bundle)
    }

    fn seal_for(
        &self,
        public: &DevicePublic,
        id: &DeviceId,
        sender: &DeviceSecret,
        bundle: &Bundle,
    ) -> Result<WrappedKeyring, KeyError> {
        Ok(seal_to(
            public,
            WrapAuth::Device(sender),
            bundle.epoch,
            &device_context(id),
            &bundle.to_bytes(),
        )?)
    }

    fn seal_for_recovery(
        &self,
        recipient: &RecoveryRecipient,
        bundle: &Bundle,
    ) -> Result<WrappedKeyring, KeyError> {
        Ok(seal_to(
            &recipient.public,
            WrapAuth::Psk(&bundle.rec_auth),
            bundle.epoch,
            &recovery_context(recipient),
            &bundle.to_bytes(),
        )?)
    }

    /// Adopt a newer bundle another device rotated for us: it must come from the account key we
    /// hold (or ourselves), be newer, and keep every key we have. Anything else keeps the local
    /// bundle. Directory errors propagate.
    fn refresh(&self, local: Bundle) -> Result<Bundle, KeyError> {
        let Some(secret) = self.existing_secret()? else {
            return Ok(local);
        };
        let Some(wrapped) = self.dir.wrapped_for(&self.me)? else {
            return Ok(local);
        };
        let allowed = [local.account.public(), secret.public()];
        let Ok(next) = self.open_bundle(
            &secret,
            &wrapped,
            WrapCheck::Devices(&allowed),
            &device_context(&self.me),
        ) else {
            return Ok(local);
        };
        if next.epoch <= local.epoch || !next.ring.retains(&local.ring) {
            return Ok(local);
        }
        self.save_bundle(&next, &local.account.public())?;
        Ok(next)
    }

    /// The directory epoch (read first, for the compare-and-swap) and the refreshed bundle.
    fn current(&self) -> Result<(u64, Bundle), KeyError> {
        let local = self.bundle()?.ok_or(KeyError::NotReady)?;
        let epoch = self.dir.epoch()?;
        let bundle = self.refresh(local)?;
        if epoch < bundle.epoch {
            return Err(KeyError::Rollback);
        }
        Ok((epoch, bundle))
    }

    /// Where this device stands. Also adopts a bundle waiting for this device (approval or
    /// rotation) and moves pairing forward.
    pub fn state(&self) -> Result<KeyState, KeyError> {
        if let Some(local) = self.bundle()? {
            // Best effort: a Ready device keeps working offline.
            let _ = self.refresh(local);
            return Ok(KeyState::Ready);
        }
        let secret = self.existing_secret()?;
        if let Some(secret) = &secret
            && self.restore(secret)?
        {
            return Ok(KeyState::Ready);
        }
        if !self.dir.has_account_key()? {
            return Ok(KeyState::NeedsSetup);
        }
        if let Some(secret) = &secret
            && let Some((code, confirmed)) = self.pairing(secret)?
        {
            return Ok(KeyState::AwaitingApproval { code, confirmed });
        }
        Ok(KeyState::Locked)
    }

    /// Take the wrap waiting for this device, if one opens from a sender we trust: ourselves, the
    /// approver we pinned while pairing once the user confirmed its code here, the account key we
    /// held before signing out (it signs the next rotation), or the signer of the bundle we held,
    /// but only for that same bundle again. An older account key that signed our last rotation
    /// may belong to a removed device, so it cannot hand us a newer epoch.
    fn restore(&self, secret: &DeviceSecret) -> Result<bool, KeyError> {
        let Some(wrapped) = self.dir.wrapped_for(&self.me)? else {
            return Ok(false);
        };
        let pin = self.pin()?;
        let mut allowed = vec![secret.public()];
        if let Some(public) = self.confirmed_approver()? {
            allowed.push(public);
        }
        if let Some(p) = &pin {
            allowed.push(p.account);
            allowed.push(p.signer);
        }
        let Ok(opened) = open_from(
            secret,
            &wrapped,
            WrapCheck::Devices(&allowed),
            &device_context(&self.me),
        ) else {
            return Ok(false);
        };
        let Ok(bundle) = Bundle::from_bytes(&opened.payload) else {
            return Ok(false);
        };
        if bundle.epoch != opened.epoch || pin.as_ref().is_some_and(|p| bundle.epoch < p.epoch) {
            return Ok(false);
        }
        let signer = opened.sender.ok_or(CryptoError::UntrustedSender)?;
        if let Some(p) = &pin {
            let strong = signer == secret.public() || signer == p.account;
            let approver = self.confirmed_approver()?.is_some_and(|a| a == signer);
            let same = bundle.epoch == p.epoch && bundle.account.public() == p.account;
            if !strong && !approver && !same {
                return Ok(false);
            }
        }
        self.save_bundle(&bundle, &signer)?;
        self.clear_pairing();
        Ok(true)
    }

    fn clear_pairing(&self) {
        self.store.delete(PAIR_NONCE_NAME);
        self.store.delete(PAIR_APPROVER_NAME);
        self.store.delete(PAIR_CONFIRMED_NAME);
    }

    /// This device's pairing nonce, if it asked for approval.
    fn pair_nonce(&self) -> Result<Option<[u8; 16]>, KeyError> {
        match self.store.load(PAIR_NONCE_NAME)? {
            Some(bytes) => Ok(Some(array::<16>(&bytes).ok_or(CryptoError::BadFormat)?)),
            None => Ok(None),
        }
    }

    /// What a confirmation binds: the pinned approver key, its nonce and this device's nonce.
    fn confirmation(&self) -> Result<Option<(DevicePublic, Vec<u8>)>, KeyError> {
        let (Some(nonce), Some((public, approver_nonce))) =
            (self.pair_nonce()?, self.approver_pin()?)
        else {
            return Ok(None);
        };
        let mut bound = public.0.to_vec();
        bound.extend_from_slice(&approver_nonce);
        bound.extend_from_slice(&nonce);
        Ok(Some((public, bound)))
    }

    /// The pinned approver, only if the user confirmed its code on this device for exactly this
    /// approver and these nonces.
    fn confirmed_approver(&self) -> Result<Option<DevicePublic>, KeyError> {
        let Some((public, bound)) = self.confirmation()? else {
            return Ok(None);
        };
        let confirmed = self.store.load(PAIR_CONFIRMED_NAME)?;
        Ok(confirmed
            .is_some_and(|c| c.as_slice() == bound.as_slice())
            .then_some(public))
    }

    /// The user confirmed on this (new) device that the code it shows matches the code on the
    /// approving device. Without this the new device trusts no approver: the directory could have
    /// answered the request itself before the real approver did. `PairingNotReady` while there is
    /// no code to confirm.
    pub fn confirm_pairing(&self) -> Result<(), KeyError> {
        if self.bundle()?.is_some() {
            return Err(KeyError::AlreadySetUp);
        }
        let Some((_, bound)) = self.confirmation()? else {
            return Err(KeyError::PairingNotReady);
        };
        self.store.save(PAIR_CONFIRMED_NAME, &bound)
    }

    fn approver_pin(&self) -> Result<Option<(DevicePublic, [u8; 16])>, KeyError> {
        let Some(bytes) = self.store.load(PAIR_APPROVER_NAME)? else {
            return Ok(None);
        };
        match (
            bytes.get(..32).and_then(array::<32>),
            bytes.get(32..).and_then(array::<16>),
        ) {
            (Some(public), Some(nonce)) => Ok(Some((DevicePublic(public), nonce))),
            _ => Err(CryptoError::BadFormat.into()),
        }
    }

    /// The new device's side of pairing. `None` if there is no live request of ours; otherwise the
    /// code (known once an approver answered) and whether the user confirmed it here. The approver
    /// is pinned before the nonce is revealed, so the directory cannot swap it afterwards. Once
    /// approved the request is gone, but the device keeps waiting for the user's confirmation
    /// while a wrap is there for it.
    fn pairing(&self, secret: &DeviceSecret) -> Result<Option<(Option<String>, bool)>, KeyError> {
        let Some(nonce) = self.pair_nonce()? else {
            return Ok(None);
        };
        let code = |public: &DevicePublic, approver_nonce: &[u8; 16]| {
            pairing_sas(public, &secret.public(), &nonce, approver_nonce)
        };
        let confirmed = self.confirmed_approver()?.is_some();
        let Some(request) = self
            .dir
            .pending()?
            .into_iter()
            .find(|r| r.device.id == self.me && r.commit == pair_commit(&nonce))
        else {
            return Ok(match self.approver_pin()? {
                Some((public, approver_nonce)) if self.dir.wrapped_for(&self.me)?.is_some() => {
                    Some((Some(code(&public, &approver_nonce)), confirmed))
                }
                _ => None,
            });
        };
        let approver = match self.approver_pin()? {
            Some(pinned) => Some(pinned),
            None => match &request.response {
                Some(r) => {
                    let mut pin = r.public.0.to_vec();
                    pin.extend_from_slice(&r.nonce);
                    self.store.save(PAIR_APPROVER_NAME, &pin)?;
                    Some((r.public, r.nonce))
                }
                None => None,
            },
        };
        let Some((public, approver_nonce)) = approver else {
            return Ok(Some((None, false)));
        };
        if request.reveal.is_none() {
            tolerate_conflict(self.dir.reveal(&self.me, nonce))?;
        }
        Ok(Some((Some(code(&public, &approver_nonce)), confirmed)))
    }

    /// Create the account key on the first device and return the recovery code, to be shown once.
    ///
    /// All crypto first, then one commit (device, own wrap, recovery), then the local save. If the
    /// local save fails, [`KeyService::state`] restores the bundle from the own wrap and
    /// [`KeyService::regenerate_recovery`] issues a new code. A failing local store is an error,
    /// never "nothing saved", so setup never runs over an existing key.
    pub fn first_setup(&self, params: KdfParams) -> Result<RecoveryCode, KeyError> {
        if self.bundle()?.is_some() || self.dir.has_account_key()? {
            return Err(KeyError::AlreadySetUp);
        }
        params.validate()?;
        let epoch = self.dir.epoch()?;
        let secret = self.secret()?;
        let code = RecoveryCode::generate()?;
        let (recipient, rec_auth) = recovery_setup(&code, 1, params)?;
        let bundle = Bundle {
            epoch: epoch.checked_add(1).ok_or(KeyError::Rollback)?,
            account: DeviceSecret::generate()?,
            rec_auth,
            ring: Keyring::generate()?,
        };
        let own = self.seal_for(&secret.public(), &self.me, &secret, &bundle)?;
        let for_recovery = self.seal_for_recovery(&recipient, &bundle)?;
        self.dir.commit(
            epoch,
            Commit {
                add: Some(self.info(&secret)),
                remove: None,
                wraps: vec![(self.me.clone(), own)],
                recovery: Some((recipient, for_recovery)),
            },
        )?;
        self.save_bundle(&bundle, &secret.public())?;
        Ok(code)
    }

    /// Ask an old device for the key: post this device's public key and a commitment to a fresh
    /// nonce. The code to compare appears in [`KeyService::state`] once an old device answered.
    pub fn request_approval(&self) -> Result<(), KeyError> {
        if self.bundle()?.is_some() {
            return Err(KeyError::AlreadySetUp);
        }
        let secret = self.secret()?;
        let nonce = random_bytes::<16>()?;
        self.store.save(PAIR_NONCE_NAME, &*nonce)?;
        self.store.delete(PAIR_APPROVER_NAME);
        self.store.delete(PAIR_CONFIRMED_NAME);
        self.dir
            .request_approval(self.info(&secret), pair_commit(&nonce))?;
        Ok(())
    }

    /// This approver's nonce for a request, created and answered once per commitment.
    fn answer(
        &self,
        secret: &DeviceSecret,
        request: &ApprovalRequest,
    ) -> Result<Option<[u8; 16]>, KeyError> {
        let name = response_name(&request.device.id);
        let stored = self.store.load(&name)?;
        let stored = stored.as_deref().and_then(|b| {
            let commit = b.get(..32).and_then(array::<32>)?;
            let nonce = b.get(32..).and_then(array::<16>)?;
            (commit == request.commit).then_some(nonce)
        });
        if request.response.is_none() {
            let nonce = match stored {
                Some(nonce) => nonce,
                None => {
                    let nonce = *random_bytes::<16>()?;
                    let mut entry = request.commit.to_vec();
                    entry.extend_from_slice(&nonce);
                    self.store.save(&name, &entry)?;
                    nonce
                }
            };
            tolerate_conflict(self.dir.respond(
                &request.device.id,
                PairResponse {
                    approver: self.me.clone(),
                    public: secret.public(),
                    nonce,
                },
            ))?;
            return Ok(None);
        }
        Ok(stored)
    }

    /// The pairing code for a request this device answered, once the new device revealed a nonce
    /// that matches its commitment.
    fn code_for(
        &self,
        secret: &DeviceSecret,
        request: &ApprovalRequest,
    ) -> Result<Option<String>, KeyError> {
        let Some(mine) = self.answer(secret, request)? else {
            return Ok(None);
        };
        let ours = request.response.as_ref().is_some_and(|r| {
            r.approver == self.me && r.public == secret.public() && r.nonce == mine
        });
        Ok(match request.reveal {
            Some(nonce) if ours && pair_commit(&nonce) == request.commit => Some(pairing_sas(
                &secret.public(),
                &request.device.public,
                &nonce,
                &mine,
            )),
            _ => None,
        })
    }

    /// Devices waiting for approval, answering new requests on the way. A code is shown only when
    /// it binds this device's key and nonce, the new device's key and its revealed nonce.
    pub fn pending(&self) -> Result<Vec<PendingApproval>, KeyError> {
        self.bundle()?.ok_or(KeyError::NotReady)?;
        let secret = self.existing_secret()?.ok_or(KeyError::NotReady)?;
        let mut out = Vec::new();
        for request in self.dir.pending()? {
            let code = self.code_for(&secret, &request)?;
            out.push(PendingApproval {
                device: request.device,
                code,
            });
        }
        Ok(out)
    }

    /// Approve a pending device after the user confirmed its code: wrap the bundle for it, signed
    /// with this device's key, and add it in one commit. `PairingNotReady` if no code can be
    /// shown for it yet.
    pub fn approve(&self, request: &DeviceId) -> Result<(), KeyError> {
        let (epoch, bundle) = self.current()?;
        let secret = self.existing_secret()?.ok_or(KeyError::NotReady)?;
        let pending = self
            .dir
            .pending()?
            .into_iter()
            .find(|r| &r.device.id == request)
            .ok_or(DirError::NotFound)?;
        // Approving adds the device, and a commit replaces a device with the same id: never let a
        // request take over a device that is already on the account.
        if self.dir.devices()?.iter().any(|d| &d.id == request) {
            return Err(KeyError::DeviceExists);
        }
        if self.code_for(&secret, &pending)?.is_none() {
            return Err(KeyError::PairingNotReady);
        }
        let wrapped = self.seal_for(&pending.device.public, request, &secret, &bundle)?;
        self.dir.commit(
            epoch,
            Commit {
                add: Some(pending.device),
                remove: None,
                wraps: vec![(request.clone(), wrapped)],
                recovery: None,
            },
        )?;
        self.store.delete(&response_name(request));
        Ok(())
    }

    /// Refuse a pending device.
    pub fn deny(&self, request: &DeviceId) -> Result<(), KeyError> {
        self.bundle()?.ok_or(KeyError::NotReady)?;
        self.dir.deny(request)?;
        self.store.delete(&response_name(request));
        Ok(())
    }

    /// Recover the account on this device with the recovery code. Does not rotate the key. The
    /// recovery wrap is authenticated by the code's key and carries its epoch; one older than what
    /// this device has seen is `Rollback`.
    pub fn recover(&self, code: &RecoveryCode) -> Result<(), KeyError> {
        let (recipient, wrapped) = self.dir.recovery()?.ok_or(DirError::NotFound)?;
        let (rsecret, rec_auth) = recovery_secret(code, &recipient)?;
        let bundle = self.open_bundle(
            &rsecret,
            &wrapped,
            WrapCheck::Psk(&rec_auth),
            &recovery_context(&recipient),
        )?;
        if *bundle.rec_auth != *rec_auth {
            return Err(CryptoError::WrongKey.into());
        }
        if self.pin()?.is_some_and(|p| bundle.epoch < p.epoch) {
            return Err(KeyError::Rollback);
        }
        let epoch = self.dir.epoch()?;
        if epoch < bundle.epoch {
            return Err(KeyError::Rollback);
        }
        let own = self.secret()?;
        let for_me = self.seal_for(&own.public(), &self.me, &own, &bundle)?;
        self.dir.commit(
            epoch,
            Commit {
                add: Some(self.info(&own)),
                remove: None,
                wraps: vec![(self.me.clone(), for_me)],
                recovery: None,
            },
        )?;
        self.save_bundle(&bundle, &own.public())?;
        Ok(())
    }

    /// Wrap `next` for `devices` (signed by the current account key) and, if given, the recovery
    /// recipient (authenticated by `next`'s recovery key).
    fn rotation(
        &self,
        current: &Bundle,
        next: &Bundle,
        devices: &[DeviceInfo],
        recovery: Option<&RecoveryRecipient>,
    ) -> Result<Commit, KeyError> {
        let mut wraps = Vec::with_capacity(devices.len());
        for device in devices {
            wraps.push((
                device.id.clone(),
                self.seal_for(&device.public, &device.id, &current.account, next)?,
            ));
        }
        let recovery = match recovery {
            Some(r) => Some((r.clone(), self.seal_for_recovery(r, next)?)),
            None => None,
        };
        Ok(Commit {
            add: None,
            remove: None,
            wraps,
            recovery,
        })
    }

    /// Remove a device and rotate the keyring, the account key and the recovery code so it cannot
    /// read data sealed from now on nor forge a recovery wrap, in one commit: the device goes away
    /// and every remaining device and a new recovery recipient get the new bundle together, or
    /// nothing changes (`Conflict` means retry). Returns the new recovery code, to be shown once.
    /// Removing the only device is refused with `LastDevice`. Removing this device signs it out.
    pub fn remove_device(
        &self,
        id: &DeviceId,
        params: KdfParams,
    ) -> Result<RecoveryCode, KeyError> {
        let (epoch, bundle) = self.current()?;
        params.validate()?;
        let devices = self.dir.devices()?;
        if !devices.iter().any(|d| &d.id == id) {
            return Err(DirError::NotFound.into());
        }
        let remaining: Vec<DeviceInfo> = devices.into_iter().filter(|d| &d.id != id).collect();
        if remaining.is_empty() {
            return Err(KeyError::LastDevice);
        }
        // The removed device knows the recovery auth key: keeping it would let it (with the
        // directory) forge a recovery wrap, so the recovery code is replaced too.
        let (code, recipient, rec_auth) = self.new_recovery(params)?;
        let next = bundle.rotated(epoch, rec_auth)?;
        let mut commit = self.rotation(&bundle, &next, &remaining, Some(&recipient))?;
        commit.remove = Some(id.clone());
        self.commit_recovery(epoch, commit, &recipient)?;
        if *id == self.me {
            self.forget_local();
        } else {
            self.keep_local(&next, &bundle.account.public());
        }
        Ok(code)
    }

    /// Commit a rotation that replaces the recovery recipient. Once it landed the old code no
    /// longer works, so a lost reply counts as success when the directory already holds our new
    /// recipient (its key is fresh, so no one else can have put it there).
    fn commit_recovery(
        &self,
        epoch: u64,
        commit: Commit,
        recipient: &RecoveryRecipient,
    ) -> Result<(), KeyError> {
        match self.dir.commit(epoch, commit) {
            Ok(_) => Ok(()),
            Err(DirError::Network) if matches!(self.dir.recovery(), Ok(Some((r, _))) if &r == recipient) => {
                Ok(())
            }
            Err(e) => Err(e.into()),
        }
    }

    /// Save the bundle after a recovery rotation landed. A failed save is not an error: the new
    /// recovery code must still reach the user. The stale local copy is dropped and
    /// [`KeyService::state`] restores the bundle from this device's wrap in the directory.
    fn keep_local(&self, next: &Bundle, signer: &DevicePublic) {
        if self.save_bundle(next, signer).is_err() {
            self.forget_local();
        }
    }

    /// A fresh recovery code and its recipient, with the next recipient id.
    fn new_recovery(
        &self,
        params: KdfParams,
    ) -> Result<(RecoveryCode, RecoveryRecipient, Zeroizing<[u8; 32]>), KeyError> {
        let id = match self.dir.recovery()? {
            Some((old, _)) => old.id.wrapping_add(1),
            None => 1,
        };
        let code = RecoveryCode::generate()?;
        let (recipient, rec_auth) = recovery_setup(&code, id, params)?;
        Ok((code, recipient, rec_auth))
    }

    /// Make a new recovery code. It replaces the old recipient and rotates the keyring and the
    /// account key, so the old code and a stale copy of its wrap give no current key.
    pub fn regenerate_recovery(&self, params: KdfParams) -> Result<RecoveryCode, KeyError> {
        let (epoch, bundle) = self.current()?;
        params.validate()?;
        let (code, recipient, rec_auth) = self.new_recovery(params)?;
        let next = bundle.rotated(epoch, rec_auth)?;
        let devices = self.dir.devices()?;
        let commit = self.rotation(&bundle, &next, &devices, Some(&recipient))?;
        self.commit_recovery(epoch, commit, &recipient)?;
        self.keep_local(&next, &bundle.account.public());
        Ok(code)
    }

    /// The account keyring from the local store. No network call; `NotReady` if there is none.
    pub fn keyring(&self) -> Result<Keyring, KeyError> {
        Ok(self.bundle()?.ok_or(KeyError::NotReady)?.ring)
    }

    /// Sign out: delete the local bundle and keep the device secret and the account pin. If the
    /// directory still holds a wrap for this device, the next [`KeyService::state`] restores it.
    pub fn forget_local(&self) {
        self.store.delete(KEYRING_NAME);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keyring::KeyId;
    use crate::memory::{MemoryDirectory, MemoryKeyStore};

    const AAD: &[u8] = b"camera/1";

    fn svc<'a>(dir: &'a MemoryDirectory, store: &'a MemoryKeyStore, id: &str) -> KeyService<'a> {
        KeyService::new(dir, store, DeviceId(id.into()), format!("device {id}"))
    }

    fn id(s: &str) -> DeviceId {
        DeviceId(s.into())
    }

    fn three() -> (
        MemoryDirectory,
        MemoryKeyStore,
        MemoryKeyStore,
        MemoryKeyStore,
    ) {
        (
            MemoryDirectory::new(),
            MemoryKeyStore::new(),
            MemoryKeyStore::new(),
            MemoryKeyStore::new(),
        )
    }

    /// Account with device "a" set up; returns the recovery code.
    fn setup_a(a: &KeyService) -> RecoveryCode {
        a.first_setup(KdfParams::FLOOR).unwrap()
    }

    fn code_on(a: &KeyService, of: &DeviceId) -> Option<String> {
        a.pending()
            .unwrap()
            .into_iter()
            .find(|p| &p.device.id == of)
            .and_then(|p| p.code)
    }

    fn awaiting(b: &KeyService) -> Option<String> {
        match b.state().unwrap() {
            KeyState::AwaitingApproval { code, .. } => code,
            other => panic!("expected AwaitingApproval, got {other:?}"),
        }
    }

    /// The full pairing dance: request, answer, pin and reveal, compare on both, approve.
    fn pair(a: &KeyService, b: &KeyService) {
        b.request_approval().unwrap();
        assert_eq!(awaiting(b), None);
        assert_eq!(code_on(a, &b.me), None);
        let on_b = awaiting(b).unwrap();
        assert_eq!(code_on(a, &b.me), Some(on_b.clone()));
        a.approve(&b.me).unwrap();
        // The new device waits for its own user to confirm the code too.
        assert_eq!(
            b.state().unwrap(),
            KeyState::AwaitingApproval {
                code: Some(on_b),
                confirmed: false
            }
        );
        b.confirm_pairing().unwrap();
        assert_eq!(b.state().unwrap(), KeyState::Ready);
    }

    fn fake_bundle(epoch: u64) -> Bundle {
        Bundle {
            epoch,
            account: DeviceSecret::generate().unwrap(),
            rec_auth: Zeroizing::new([0; 32]),
            ring: Keyring::generate().unwrap(),
        }
    }

    fn bundle_of(store: &MemoryKeyStore) -> Bundle {
        Bundle::from_bytes(&store.load(KEYRING_NAME).unwrap().unwrap()).unwrap()
    }

    fn secret_of(store: &MemoryKeyStore) -> DeviceSecret {
        DeviceSecret::from_bytes(&store.load(DEVICE_SECRET_NAME).unwrap().unwrap()).unwrap()
    }

    /// A wrap for device `to` as anyone holding `sender` could make it.
    fn forge(sender: &DeviceSecret, to: &DevicePublic, to_id: &str, b: &Bundle) -> WrappedKeyring {
        seal_to(
            to,
            WrapAuth::Device(sender),
            b.epoch,
            &device_context(&id(to_id)),
            &b.to_bytes(),
        )
        .unwrap()
    }

    #[test]
    fn fresh_account_needs_setup() {
        let (dir, store) = (MemoryDirectory::new(), MemoryKeyStore::new());
        assert_eq!(
            svc(&dir, &store, "a").state().unwrap(),
            KeyState::NeedsSetup
        );
        assert_eq!(
            svc(&dir, &store, "a").keyring().err(),
            Some(KeyError::NotReady)
        );
    }

    #[test]
    fn first_setup_makes_device_ready_and_registers_everything() {
        let (dir, store) = (MemoryDirectory::new(), MemoryKeyStore::new());
        let a = svc(&dir, &store, "a");
        let code = setup_a(&a);
        assert_eq!(a.state().unwrap(), KeyState::Ready);
        assert!(RecoveryCode::parse(&code.display()).is_ok());
        assert_eq!(dir.devices().unwrap().len(), 1);
        assert!(dir.wrapped_for(&id("a")).unwrap().is_some());
        assert!(dir.recovery().unwrap().is_some());
        assert_eq!(dir.epoch().unwrap(), 1);
        assert_eq!(bundle_of(&store).epoch, 1);
        assert!(store.load(ACCOUNT_PIN_NAME).unwrap().is_some());
        assert!(store.load(DEVICE_SECRET_NAME).unwrap().is_some());
        assert_eq!(a.keyring().unwrap().current_id(), KeyId(1));
    }

    #[test]
    fn first_setup_twice_is_refused() {
        let (dir, store) = (MemoryDirectory::new(), MemoryKeyStore::new());
        let a = svc(&dir, &store, "a");
        setup_a(&a);
        assert_eq!(
            a.first_setup(KdfParams::FLOOR).err(),
            Some(KeyError::AlreadySetUp)
        );
        let other_store = MemoryKeyStore::new();
        let c = svc(&dir, &other_store, "c");
        assert_eq!(
            c.first_setup(KdfParams::FLOOR).err(),
            Some(KeyError::AlreadySetUp)
        );
    }

    #[test]
    fn first_setup_with_weak_params_writes_nothing() {
        let (dir, store) = (MemoryDirectory::new(), MemoryKeyStore::new());
        let a = svc(&dir, &store, "a");
        let weak = KdfParams {
            m_kib: 8,
            t: 1,
            p: 1,
        };
        assert_eq!(
            a.first_setup(weak).err(),
            Some(KeyError::Crypto(CryptoError::WeakKdf))
        );
        assert!(!dir.has_account_key().unwrap());
        assert!(dir.devices().unwrap().is_empty());
        assert!(store.load(KEYRING_NAME).unwrap().is_none());
    }

    #[test]
    fn a_failing_store_load_never_starts_first_setup() {
        let (dir, store) = (MemoryDirectory::new(), MemoryKeyStore::new());
        let a = svc(&dir, &store, "a");
        store.fail_load(true);
        assert_eq!(a.state().err(), Some(KeyError::Store));
        assert_eq!(a.first_setup(KdfParams::FLOOR).err(), Some(KeyError::Store));
        assert!(!dir.has_account_key().unwrap());
        assert_eq!(dir.epoch().unwrap(), 0);
    }

    #[test]
    fn second_device_is_approved_with_matching_codes_and_shares_data() {
        let (dir, store_a, store_b, _) = three();
        let (a, b) = (svc(&dir, &store_a, "a"), svc(&dir, &store_b, "b"));
        setup_a(&a);
        assert_eq!(b.state().unwrap(), KeyState::Locked);
        pair(&a, &b);
        assert!(a.pending().unwrap().is_empty());
        assert_eq!(dir.devices().unwrap().len(), 2);
        // Pairing state is cleaned up on both sides.
        assert!(store_b.load(PAIR_NONCE_NAME).unwrap().is_none());
        assert!(store_b.load(PAIR_APPROVER_NAME).unwrap().is_none());
        assert!(store_b.load(PAIR_CONFIRMED_NAME).unwrap().is_none());
        assert!(store_a.load(&response_name(&id("b"))).unwrap().is_none());
        let from_a = a.keyring().unwrap().seal(AAD, b"from a").unwrap();
        let from_b = b.keyring().unwrap().seal(AAD, b"from b").unwrap();
        assert_eq!(b.keyring().unwrap().open(AAD, &from_a).unwrap(), b"from a");
        assert_eq!(a.keyring().unwrap().open(AAD, &from_b).unwrap(), b"from b");
    }

    #[test]
    fn a_swapped_device_key_shows_a_different_code() {
        // The directory replaces the new device's key with its own (it could grind any key it
        // likes): the code commits to both keys and both nonces, so the user sees a mismatch.
        let (dir, store_a, store_b, _) = three();
        let (a, b) = (svc(&dir, &store_a, "a"), svc(&dir, &store_b, "b"));
        setup_a(&a);
        b.request_approval().unwrap();
        let attacker = DeviceSecret::generate().unwrap().public();
        dir.tamper_pending(&id("b"), |r| r.device.public = attacker);
        assert_eq!(code_on(&a, &id("b")), None);
        let on_b = awaiting(&b).unwrap();
        let on_a = code_on(&a, &id("b")).unwrap();
        assert_ne!(on_a, on_b);
    }

    #[test]
    fn the_approver_is_pinned_before_the_nonce_is_revealed() {
        let (dir, store_a, store_b, _) = three();
        let (a, b) = (svc(&dir, &store_a, "a"), svc(&dir, &store_b, "b"));
        setup_a(&a);
        b.request_approval().unwrap();
        code_on(&a, &id("b"));
        let on_b = awaiting(&b).unwrap();
        // The directory now swaps the answer for its own key: b keeps the pinned approver.
        let attacker = DeviceSecret::generate().unwrap();
        dir.tamper_pending(&id("b"), |r| {
            r.response = Some(PairResponse {
                approver: id("x"),
                public: attacker.public(),
                nonce: [3; 16],
            });
        });
        assert_eq!(awaiting(&b), Some(on_b));
        // A wrap from the attacker's key is not accepted.
        let fake = Bundle {
            epoch: 1,
            account: DeviceSecret::generate().unwrap(),
            rec_auth: Zeroizing::new([0; 32]),
            ring: Keyring::generate().unwrap(),
        };
        let b_pub = secret_of(&store_b).public();
        dir.put_wrapped_raw(&id("b"), forge(&attacker, &b_pub, "b", &fake));
        assert!(matches!(
            b.state().unwrap(),
            KeyState::AwaitingApproval { .. }
        ));
        assert_eq!(b.keyring().err(), Some(KeyError::NotReady));
    }

    #[test]
    fn a_forged_answer_before_the_approver_is_not_trusted_without_confirmation() {
        // The directory answers b's request itself before a does, then plants a wrap from its
        // own key: b pins it, but only the user's confirmation on b makes b trust an approver.
        let (dir, store_a, store_b, _) = three();
        let (a, b) = (svc(&dir, &store_a, "a"), svc(&dir, &store_b, "b"));
        setup_a(&a);
        b.request_approval().unwrap();
        let attacker = DeviceSecret::generate().unwrap();
        dir.respond(
            &id("b"),
            PairResponse {
                approver: id("a"),
                public: attacker.public(),
                nonce: [7; 16],
            },
        )
        .unwrap();
        let on_b = awaiting(&b).unwrap();
        let b_pub = secret_of(&store_b).public();
        dir.put_wrapped_raw(&id("b"), forge(&attacker, &b_pub, "b", &fake_bundle(1)));
        assert_eq!(
            b.state().unwrap(),
            KeyState::AwaitingApproval {
                code: Some(on_b),
                confirmed: false
            }
        );
        assert_eq!(b.keyring().err(), Some(KeyError::NotReady));
        // The real approver never shows a code for an answer that is not its own.
        assert_eq!(code_on(&a, &id("b")), None);
        assert_eq!(a.approve(&id("b")).err(), Some(KeyError::PairingNotReady));
    }

    #[test]
    fn a_confirmation_binds_the_pinned_approver_and_both_nonces() {
        let (dir, store_a, store_b, _) = three();
        let (a, b) = (svc(&dir, &store_a, "a"), svc(&dir, &store_b, "b"));
        setup_a(&a);
        b.request_approval().unwrap();
        assert_eq!(b.confirm_pairing().err(), Some(KeyError::PairingNotReady));
        code_on(&a, &id("b"));
        awaiting(&b).unwrap();
        b.confirm_pairing().unwrap();
        // The local approver pin is swapped (say, by a later bug or a restored backup): the old
        // confirmation no longer counts and a wrap from that key is refused.
        let attacker = DeviceSecret::generate().unwrap();
        let mut pin = attacker.public().0.to_vec();
        pin.extend_from_slice(&[7; 16]);
        store_b.save(PAIR_APPROVER_NAME, &pin).unwrap();
        let b_pub = secret_of(&store_b).public();
        dir.put_wrapped_raw(&id("b"), forge(&attacker, &b_pub, "b", &fake_bundle(1)));
        assert!(matches!(
            b.state().unwrap(),
            KeyState::AwaitingApproval {
                confirmed: false,
                ..
            }
        ));
        // A new request clears the confirmation.
        b.request_approval().unwrap();
        assert!(store_b.load(PAIR_CONFIRMED_NAME).unwrap().is_none());
    }

    #[test]
    fn confirming_before_or_after_the_approval_both_end_ready() {
        let (dir, store_a, store_b, _) = three();
        let (a, b) = (svc(&dir, &store_a, "a"), svc(&dir, &store_b, "b"));
        setup_a(&a);
        b.request_approval().unwrap();
        code_on(&a, &id("b"));
        let on_b = awaiting(&b).unwrap();
        b.confirm_pairing().unwrap();
        assert_eq!(
            b.state().unwrap(),
            KeyState::AwaitingApproval {
                code: Some(on_b),
                confirmed: true
            }
        );
        assert!(code_on(&a, &id("b")).is_some());
        a.approve(&id("b")).unwrap();
        assert_eq!(b.state().unwrap(), KeyState::Ready);
        assert_eq!(b.confirm_pairing().err(), Some(KeyError::AlreadySetUp));
    }

    #[test]
    fn approve_refuses_a_request_for_an_existing_device_id() {
        let (dir, store_a, store_b, _) = three();
        let (a, b) = (svc(&dir, &store_a, "a"), svc(&dir, &store_b, "b"));
        setup_a(&a);
        pair(&a, &b);
        // Someone posts a request under b's id with another key, then plays it through.
        let (store_x, _, _, _) = (MemoryKeyStore::new(), (), (), ());
        let x = svc(&dir, &store_x, "b");
        x.request_approval().unwrap();
        code_on(&a, &id("b"));
        awaiting(&x).unwrap();
        assert!(code_on(&a, &id("b")).is_some());
        assert_eq!(a.approve(&id("b")).err(), Some(KeyError::DeviceExists));
        let listed = dir.devices().unwrap();
        let b_listed = listed.iter().find(|d| d.id == id("b")).unwrap();
        assert_eq!(b_listed.public, secret_of(&store_b).public());
        assert_eq!(b.keyring().unwrap().current_id(), KeyId(1));
    }

    #[test]
    fn a_reveal_that_misses_the_commitment_shows_no_code() {
        let (dir, store_a, store_b, _) = three();
        let (a, b) = (svc(&dir, &store_a, "a"), svc(&dir, &store_b, "b"));
        setup_a(&a);
        b.request_approval().unwrap();
        code_on(&a, &id("b"));
        awaiting(&b).unwrap();
        dir.tamper_pending(&id("b"), |r| r.reveal = Some([9; 16]));
        assert_eq!(code_on(&a, &id("b")), None);
        assert_eq!(a.approve(&id("b")).err(), Some(KeyError::PairingNotReady));
    }

    #[test]
    fn approve_before_the_code_is_shown_is_not_ready() {
        let (dir, store_a, store_b, _) = three();
        let (a, b) = (svc(&dir, &store_a, "a"), svc(&dir, &store_b, "b"));
        setup_a(&a);
        b.request_approval().unwrap();
        assert_eq!(a.approve(&id("b")).err(), Some(KeyError::PairingNotReady));
        assert!(dir.wrapped_for(&id("b")).unwrap().is_none());
    }

    #[test]
    fn approve_needs_a_ready_device_and_a_known_request() {
        let (dir, store_a, store_b, _) = three();
        let (a, b) = (svc(&dir, &store_a, "a"), svc(&dir, &store_b, "b"));
        setup_a(&a);
        assert_eq!(b.approve(&id("x")).err(), Some(KeyError::NotReady));
        assert_eq!(
            a.approve(&id("x")).err(),
            Some(KeyError::Dir(DirError::NotFound))
        );
    }

    #[test]
    fn ready_device_cannot_request_approval() {
        let (dir, store) = (MemoryDirectory::new(), MemoryKeyStore::new());
        let a = svc(&dir, &store, "a");
        setup_a(&a);
        assert_eq!(a.request_approval().err(), Some(KeyError::AlreadySetUp));
    }

    #[test]
    fn denied_device_stays_locked_and_can_ask_again() {
        let (dir, store_a, store_b, _) = three();
        let (a, b) = (svc(&dir, &store_a, "a"), svc(&dir, &store_b, "b"));
        setup_a(&a);
        b.request_approval().unwrap();
        a.deny(&id("b")).unwrap();
        assert!(a.pending().unwrap().is_empty());
        assert_eq!(b.state().unwrap(), KeyState::Locked);
        assert!(dir.wrapped_for(&id("b")).unwrap().is_none());
        b.request_approval().unwrap();
        assert_eq!(awaiting(&b), None);
    }

    #[test]
    fn an_expired_request_returns_the_device_to_locked() {
        let (dir, store_a, store_b, _) = three();
        let (a, b) = (svc(&dir, &store_a, "a"), svc(&dir, &store_b, "b"));
        setup_a(&a);
        b.request_approval().unwrap();
        dir.advance_clock(crate::memory::PAIRING_TTL_SECS);
        assert_eq!(b.state().unwrap(), KeyState::Locked);
        assert!(a.pending().unwrap().is_empty());
    }

    #[test]
    fn too_many_requests_are_limited() {
        let (dir, store_a, store_b, _) = three();
        let (a, b) = (svc(&dir, &store_a, "a"), svc(&dir, &store_b, "b"));
        setup_a(&a);
        for _ in 0..crate::memory::PAIRING_REQUESTS_PER_HOUR {
            b.request_approval().unwrap();
        }
        assert_eq!(
            b.request_approval().err(),
            Some(KeyError::Dir(DirError::Limited))
        );
    }

    #[test]
    fn recovery_code_restores_a_fresh_device() {
        let (dir, store_a, store_c, _) = three();
        let (a, c) = (svc(&dir, &store_a, "a"), svc(&dir, &store_c, "c"));
        let code = setup_a(&a);
        let sealed = a.keyring().unwrap().seal(AAD, b"old data").unwrap();
        let typed = RecoveryCode::parse(&code.display().to_lowercase()).unwrap();
        c.recover(&typed).unwrap();
        assert_eq!(c.state().unwrap(), KeyState::Ready);
        assert_eq!(
            c.keyring().unwrap().open(AAD, &sealed).unwrap(),
            b"old data"
        );
        assert_eq!(dir.devices().unwrap().len(), 2);
        assert!(dir.wrapped_for(&id("c")).unwrap().is_some());
    }

    #[test]
    fn wrong_recovery_code_is_refused_and_leaves_device_locked() {
        let (dir, store_a, store_c, _) = three();
        let (a, c) = (svc(&dir, &store_a, "a"), svc(&dir, &store_c, "c"));
        setup_a(&a);
        let wrong = RecoveryCode::generate().unwrap();
        assert_eq!(
            c.recover(&wrong).err(),
            Some(KeyError::Crypto(CryptoError::BadRecoveryCode))
        );
        assert_eq!(c.state().unwrap(), KeyState::Locked);
        assert_eq!(dir.devices().unwrap().len(), 1);
    }

    #[test]
    fn recover_without_a_recovery_recipient_is_not_found() {
        let (dir, store) = (MemoryDirectory::new(), MemoryKeyStore::new());
        let c = svc(&dir, &store, "c");
        let code = RecoveryCode::generate().unwrap();
        assert_eq!(
            c.recover(&code).err(),
            Some(KeyError::Dir(DirError::NotFound))
        );
    }

    #[test]
    fn regenerating_the_recovery_code_invalidates_the_old_one() {
        let (dir, store_a, store_c, _) = three();
        let (a, c) = (svc(&dir, &store_a, "a"), svc(&dir, &store_c, "c"));
        let old = setup_a(&a);
        let new = a.regenerate_recovery(KdfParams::FLOOR).unwrap();
        assert_eq!(dir.recovery().unwrap().unwrap().0.id, 2);
        assert_eq!(a.keyring().unwrap().current_id(), KeyId(2));
        assert_eq!(
            c.recover(&old).err(),
            Some(KeyError::Crypto(CryptoError::BadRecoveryCode))
        );
        c.recover(&new).unwrap();
        assert_eq!(c.state().unwrap(), KeyState::Ready);
        assert_eq!(c.keyring().unwrap().current_id(), KeyId(2));
    }

    #[test]
    fn a_stale_recovery_blob_after_regenerate_is_useless() {
        let (dir, store_a, store_c, _) = three();
        let (a, c) = (svc(&dir, &store_a, "a"), svc(&dir, &store_c, "c"));
        let old = setup_a(&a);
        let (stale_r, stale_w) = dir.recovery().unwrap().unwrap();
        a.regenerate_recovery(KdfParams::FLOOR).unwrap();
        let after = a.keyring().unwrap().seal(AAD, b"after").unwrap();
        // The directory kept the old blob and serves it again.
        dir.set_recovery_raw(stale_r.clone(), stale_w.clone());
        // A fresh device gets only the old key: data sealed after regenerate stays closed.
        c.recover(&old).unwrap();
        assert_eq!(
            c.keyring().unwrap().open(AAD, &after).err(),
            Some(CryptoError::UnknownKey(KeyId(2)))
        );
        // Its rotations are signed by the old account key, which the others no longer trust.
        c.regenerate_recovery(KdfParams::FLOOR).unwrap();
        assert_eq!(a.state().unwrap(), KeyState::Ready);
        assert_eq!(a.keyring().unwrap().current_id(), KeyId(2));
        assert_eq!(a.keyring().unwrap().open(AAD, &after).unwrap(), b"after");
        // A device that has seen the newer epoch refuses the stale blob outright.
        a.forget_local();
        dir.set_recovery_raw(stale_r, stale_w);
        assert_eq!(a.recover(&old).err(), Some(KeyError::Rollback));
    }

    #[test]
    fn regenerate_needs_a_keyring() {
        let (dir, store) = (MemoryDirectory::new(), MemoryKeyStore::new());
        let c = svc(&dir, &store, "c");
        assert_eq!(
            c.regenerate_recovery(KdfParams::FLOOR).err(),
            Some(KeyError::NotReady)
        );
    }

    #[test]
    fn removing_a_device_rotates_the_key_and_locks_it_out() {
        let (dir, store_a, store_b, store_c) = three();
        let (a, b, c) = (
            svc(&dir, &store_a, "a"),
            svc(&dir, &store_b, "b"),
            svc(&dir, &store_c, "c"),
        );
        let code = setup_a(&a);
        pair(&a, &b);
        pair(&a, &c);

        let before = a.keyring().unwrap().seal(AAD, b"before").unwrap();
        let b_old_ring = b.keyring().unwrap();
        let new_code = a.remove_device(&id("b"), KdfParams::FLOOR).unwrap();
        assert_ne!(new_code.display(), code.display());

        let ring_a = a.keyring().unwrap();
        assert_eq!(ring_a.current_id(), KeyId(2));
        let after = ring_a.seal(AAD, b"after").unwrap();
        // The removed device keeps its old keys: old data opens, new data does not.
        assert_eq!(b_old_ring.open(AAD, &before).unwrap(), b"before");
        assert_eq!(
            b_old_ring.open(AAD, &after).err(),
            Some(CryptoError::UnknownKey(KeyId(2)))
        );
        assert!(dir.wrapped_for(&id("b")).unwrap().is_none());
        assert_eq!(dir.devices().unwrap().len(), 2);
        assert_eq!(b.state().unwrap(), KeyState::Ready);
        assert_eq!(b.keyring().unwrap().current_id(), KeyId(1));
        // The other device picks up the rotation in state().
        assert_eq!(ring_a.open(AAD, &before).unwrap(), b"before");
        assert_eq!(c.state().unwrap(), KeyState::Ready);
        assert_eq!(c.keyring().unwrap().current_id(), KeyId(2));
        assert_eq!(c.keyring().unwrap().open(AAD, &after).unwrap(), b"after");
        // The recovery code is replaced: the old one is refused, the new one yields the rotation.
        let store_d = MemoryKeyStore::new();
        let d = svc(&dir, &store_d, "d");
        assert!(d.recover(&code).is_err());
        d.recover(&new_code).unwrap();
        assert_eq!(d.keyring().unwrap().open(AAD, &after).unwrap(), b"after");
    }

    #[test]
    fn a_removed_device_cannot_forge_a_recovery_wrap() {
        // b knows the recovery auth key of its last bundle. After its removal the recipient and
        // its auth key are new, so a wrap b seals for the recovery recipient does not open.
        let (dir, store_a, store_b, _) = three();
        let (a, b) = (svc(&dir, &store_a, "a"), svc(&dir, &store_b, "b"));
        setup_a(&a);
        pair(&a, &b);
        let old = bundle_of(&store_b);
        let new_code = a.remove_device(&id("b"), KdfParams::FLOOR).unwrap();
        let (recipient, _) = dir.recovery().unwrap().unwrap();
        let mut ring = old.ring.clone();
        ring.rotate().unwrap();
        ring.rotate().unwrap();
        let evil = Bundle {
            epoch: dir.epoch().unwrap(),
            account: DeviceSecret::generate().unwrap(),
            rec_auth: old.rec_auth.clone(),
            ring,
        };
        let forged = seal_to(
            &recipient.public,
            WrapAuth::Psk(&old.rec_auth),
            evil.epoch,
            &recovery_context(&recipient),
            &evil.to_bytes(),
        )
        .unwrap();
        dir.set_recovery_raw(recipient, forged);
        let store_d = MemoryKeyStore::new();
        let d = svc(&dir, &store_d, "d");
        assert!(d.recover(&new_code).is_err());
        assert_eq!(d.keyring().err(), Some(KeyError::NotReady));
    }

    #[test]
    fn a_removed_device_cannot_fork_a_device_that_refreshed_past_the_rotation() {
        // c removed b and a refreshed: b still holds the old account key and signs a higher
        // epoch superset ring for a. a only trusts the new account key now, so it is refused.
        let (dir, store_a, store_b, store_c) = three();
        let (a, b, c) = (
            svc(&dir, &store_a, "a"),
            svc(&dir, &store_b, "b"),
            svc(&dir, &store_c, "c"),
        );
        setup_a(&a);
        pair(&a, &b);
        pair(&a, &c);
        c.remove_device(&id("b"), KdfParams::FLOOR).unwrap();
        assert_eq!(a.state().unwrap(), KeyState::Ready);
        let real = bundle_of(&store_a);
        assert_eq!(real.ring.current_id(), KeyId(2));
        let old = bundle_of(&store_b);
        let mut ring = real.ring.clone();
        ring.rotate().unwrap();
        let forked = Bundle {
            epoch: real.epoch + 5,
            account: DeviceSecret::generate().unwrap(),
            rec_auth: old.rec_auth.clone(),
            ring,
        };
        let a_pub = secret_of(&store_a).public();
        dir.put_wrapped_raw(&id("a"), forge(&old.account, &a_pub, "a", &forked));
        assert_eq!(a.state().unwrap(), KeyState::Ready);
        assert_eq!(a.keyring().unwrap().current_id(), KeyId(2));
        // Signed out, a does not take it either: the old account key only re-delivers the
        // bundle a held, never a newer one.
        a.forget_local();
        assert_eq!(a.state().unwrap(), KeyState::Locked);
        assert_eq!(a.keyring().err(), Some(KeyError::NotReady));
    }

    #[test]
    fn removed_device_signed_out_is_locked() {
        let (dir, store_a, store_b, _) = three();
        let (a, b) = (svc(&dir, &store_a, "a"), svc(&dir, &store_b, "b"));
        setup_a(&a);
        pair(&a, &b);
        a.remove_device(&id("b"), KdfParams::FLOOR).unwrap();
        b.forget_local();
        assert_eq!(b.state().unwrap(), KeyState::Locked);
    }

    #[test]
    fn removing_the_only_device_is_refused() {
        let (dir, store) = (MemoryDirectory::new(), MemoryKeyStore::new());
        let a = svc(&dir, &store, "a");
        setup_a(&a);
        assert_eq!(
            a.remove_device(&id("a"), KdfParams::FLOOR).err(),
            Some(KeyError::LastDevice)
        );
        assert_eq!(a.state().unwrap(), KeyState::Ready);
        assert_eq!(a.keyring().unwrap().current_id(), KeyId(1));
        assert_eq!(dir.devices().unwrap().len(), 1);
    }

    #[test]
    fn removing_an_unknown_device_is_not_found() {
        let (dir, store) = (MemoryDirectory::new(), MemoryKeyStore::new());
        let a = svc(&dir, &store, "a");
        setup_a(&a);
        assert_eq!(
            a.remove_device(&id("zz"), KdfParams::FLOOR).err(),
            Some(KeyError::Dir(DirError::NotFound))
        );
    }

    #[test]
    fn a_device_can_remove_itself_when_others_remain() {
        let (dir, store_a, store_b, _) = three();
        let (a, b) = (svc(&dir, &store_a, "a"), svc(&dir, &store_b, "b"));
        setup_a(&a);
        pair(&a, &b);
        a.remove_device(&id("a"), KdfParams::FLOOR).unwrap();
        assert_eq!(a.keyring().err(), Some(KeyError::NotReady));
        assert_eq!(b.state().unwrap(), KeyState::Ready);
        assert_eq!(b.keyring().unwrap().current_id(), KeyId(2));
        assert_eq!(dir.devices().unwrap().len(), 1);
    }

    #[test]
    fn a_concurrent_rotation_conflicts_and_a_retry_succeeds() {
        let (dir, store_a, store_b, store_c) = three();
        let (a, b, c) = (
            svc(&dir, &store_a, "a"),
            svc(&dir, &store_b, "b"),
            svc(&dir, &store_c, "c"),
        );
        setup_a(&a);
        pair(&a, &b);
        pair(&a, &c);
        // Another writer gets in between: nothing of this rotation is applied.
        dir.bump_epoch_before_next_commit();
        let epoch = dir.epoch().unwrap();
        assert_eq!(
            a.remove_device(&id("c"), KdfParams::FLOOR).err(),
            Some(KeyError::Dir(DirError::Conflict))
        );
        assert_eq!(dir.devices().unwrap().len(), 3);
        assert_eq!(a.keyring().unwrap().current_id(), KeyId(1));
        assert_eq!(dir.epoch().unwrap(), epoch + 1);
        a.remove_device(&id("c"), KdfParams::FLOOR).unwrap();
        assert_eq!(dir.devices().unwrap().len(), 2);
        // b had not seen a's rotation yet; its own rotation adopts it first and keeps every key.
        b.regenerate_recovery(KdfParams::FLOOR).unwrap();
        assert_eq!(
            b.keyring().unwrap().ids(),
            vec![KeyId(1), KeyId(2), KeyId(3)]
        );
        assert_eq!(a.state().unwrap(), KeyState::Ready);
        assert_eq!(a.keyring().unwrap().current_id(), KeyId(3));
    }

    #[test]
    fn forget_local_then_state_restores_from_the_waiting_wrap() {
        let (dir, store_a, store_b, store_c) = three();
        let (a, b, c) = (
            svc(&dir, &store_a, "a"),
            svc(&dir, &store_b, "b"),
            svc(&dir, &store_c, "c"),
        );
        setup_a(&a);
        a.forget_local();
        assert_eq!(a.keyring().err(), Some(KeyError::NotReady));
        assert!(store_a.load(DEVICE_SECRET_NAME).unwrap().is_some());
        assert_eq!(a.state().unwrap(), KeyState::Ready);
        // A paired device restores the approver's wrap; another one the rotation wrap.
        pair(&a, &b);
        b.forget_local();
        assert_eq!(b.state().unwrap(), KeyState::Ready);
        pair(&a, &c);
        a.remove_device(&id("b"), KdfParams::FLOOR).unwrap();
        assert_eq!(c.state().unwrap(), KeyState::Ready);
        c.forget_local();
        assert_eq!(c.state().unwrap(), KeyState::Ready);
        assert_eq!(c.keyring().unwrap().current_id(), KeyId(2));
    }

    #[test]
    fn a_server_forged_wrap_is_rejected() {
        let (dir, store_a, store_b, _) = three();
        let (a, b) = (svc(&dir, &store_a, "a"), svc(&dir, &store_b, "b"));
        setup_a(&a);
        pair(&a, &b);
        let real = bundle_of(&store_a);
        let mut ring = real.ring.clone();
        ring.rotate().unwrap();
        let forged = Bundle {
            epoch: real.epoch + 1,
            account: DeviceSecret::generate().unwrap(),
            rec_auth: real.rec_auth.clone(),
            ring,
        };
        let server = DeviceSecret::generate().unwrap();
        let b_pub = secret_of(&store_b).public();
        dir.put_wrapped_raw(&id("b"), forge(&server, &b_pub, "b", &forged));
        assert_eq!(b.state().unwrap(), KeyState::Ready);
        assert_eq!(b.keyring().unwrap().current_id(), KeyId(1));
        // Signed out, the device does not take it either.
        b.forget_local();
        assert_eq!(b.state().unwrap(), KeyState::Locked);
    }

    #[test]
    fn a_ring_that_changes_or_drops_a_key_is_rejected() {
        let (dir, store_a, store_b, _) = three();
        let (a, b) = (svc(&dir, &store_a, "a"), svc(&dir, &store_b, "b"));
        setup_a(&a);
        pair(&a, &b);
        let real = bundle_of(&store_a);
        let b_pub = secret_of(&store_b).public();
        let sealed = a.keyring().unwrap().seal(AAD, b"old").unwrap();
        // Even signed by the account key, a ring whose key 1 is different is refused.
        let mut other = Keyring::generate().unwrap();
        other.rotate().unwrap();
        let changed = Bundle {
            epoch: real.epoch + 1,
            account: DeviceSecret::from_bytes(&*real.account.to_bytes()).unwrap(),
            rec_auth: real.rec_auth.clone(),
            ring: other,
        };
        dir.put_wrapped_raw(&id("b"), forge(&real.account, &b_pub, "b", &changed));
        assert_eq!(b.state().unwrap(), KeyState::Ready);
        assert_eq!(b.keyring().unwrap().ids(), vec![KeyId(1)]);
        assert_eq!(b.keyring().unwrap().open(AAD, &sealed).unwrap(), b"old");
        // Same for a ring that has only fresh keys.
        let fresh = Bundle {
            epoch: real.epoch + 2,
            account: DeviceSecret::from_bytes(&*real.account.to_bytes()).unwrap(),
            rec_auth: real.rec_auth.clone(),
            ring: Keyring::generate().unwrap(),
        };
        dir.put_wrapped_raw(&id("b"), forge(&real.account, &b_pub, "b", &fresh));
        assert_eq!(b.state().unwrap(), KeyState::Ready);
        assert_eq!(b.keyring().unwrap().open(AAD, &sealed).unwrap(), b"old");
    }

    #[test]
    fn a_replayed_old_wrap_is_rejected() {
        let (dir, store_a, store_b, _) = three();
        let (a, b) = (svc(&dir, &store_a, "a"), svc(&dir, &store_b, "b"));
        setup_a(&a);
        let old_a = dir.wrapped_for(&id("a")).unwrap().unwrap();
        pair(&a, &b);
        let old_b = dir.wrapped_for(&id("b")).unwrap().unwrap();
        b.regenerate_recovery(KdfParams::FLOOR).unwrap();
        assert_eq!(a.state().unwrap(), KeyState::Ready);
        assert_eq!(a.keyring().unwrap().current_id(), KeyId(2));
        // Ready devices keep the newer bundle.
        dir.put_wrapped_raw(&id("b"), old_b);
        assert_eq!(b.state().unwrap(), KeyState::Ready);
        assert_eq!(b.keyring().unwrap().current_id(), KeyId(2));
        // A signed-out device refuses a wrap older than its pin, even its own.
        let current_a = dir.wrapped_for(&id("a")).unwrap().unwrap();
        a.forget_local();
        dir.put_wrapped_raw(&id("a"), old_a);
        assert_eq!(a.state().unwrap(), KeyState::Locked);
        dir.put_wrapped_raw(&id("a"), current_a);
        assert_eq!(a.state().unwrap(), KeyState::Ready);
        assert_eq!(a.keyring().unwrap().current_id(), KeyId(2));
    }

    #[test]
    fn a_directory_that_went_back_in_time_is_a_rollback() {
        let (dir, store) = (MemoryDirectory::new(), MemoryKeyStore::new());
        setup_a(&svc(&dir, &store, "a"));
        let reset = MemoryDirectory::new();
        let a = svc(&reset, &store, "a");
        assert_eq!(
            a.regenerate_recovery(KdfParams::FLOOR).err(),
            Some(KeyError::Rollback)
        );
    }

    #[test]
    fn failed_local_save_in_first_setup_heals_through_state() {
        let (dir, store) = (MemoryDirectory::new(), MemoryKeyStore::new());
        let a = svc(&dir, &store, "a");
        store.fail_name(KEYRING_NAME);
        assert_eq!(a.first_setup(KdfParams::FLOOR).err(), Some(KeyError::Store));
        store.fail_name("");
        assert!(dir.has_account_key().unwrap());
        assert_eq!(a.state().unwrap(), KeyState::Ready);
        // No recovery code was shown, so the user makes a new one.
        assert!(a.regenerate_recovery(KdfParams::FLOOR).is_ok());
    }

    #[test]
    fn regenerate_still_returns_the_new_code_when_the_local_save_fails() {
        // The commit already made the old code useless, so the new one must not be lost.
        let (dir, store) = (MemoryDirectory::new(), MemoryKeyStore::new());
        let a = svc(&dir, &store, "a");
        setup_a(&a);
        store.fail_name(KEYRING_NAME);
        let code = a.regenerate_recovery(KdfParams::FLOOR).unwrap();
        store.fail_name("");
        assert_eq!(a.state().unwrap(), KeyState::Ready);
        assert_eq!(bundle_of(&store).epoch, dir.epoch().unwrap());
        let store_d = MemoryKeyStore::new();
        svc(&dir, &store_d, "d").recover(&code).unwrap();
    }

    #[test]
    fn remove_still_returns_the_new_code_when_the_local_save_fails() {
        let (dir, store_a, store_b, _) = three();
        let (a, b) = (svc(&dir, &store_a, "a"), svc(&dir, &store_b, "b"));
        setup_a(&a);
        pair(&a, &b);
        store_a.fail_name(KEYRING_NAME);
        let code = a.remove_device(&id("b"), KdfParams::FLOOR).unwrap();
        store_a.fail_name("");
        assert_eq!(a.state().unwrap(), KeyState::Ready);
        assert_eq!(bundle_of(&store_a).epoch, dir.epoch().unwrap());
        let store_d = MemoryKeyStore::new();
        svc(&dir, &store_d, "d").recover(&code).unwrap();
    }

    #[test]
    fn a_lost_commit_reply_still_returns_the_new_code() {
        let (dir, store_a, store_b, _) = three();
        let (a, b) = (svc(&dir, &store_a, "a"), svc(&dir, &store_b, "b"));
        setup_a(&a);
        pair(&a, &b);
        dir.lose_next_commit_reply();
        let code = a.regenerate_recovery(KdfParams::FLOOR).unwrap();
        dir.lose_next_commit_reply();
        let code2 = a.remove_device(&id("b"), KdfParams::FLOOR).unwrap();
        assert_eq!(a.state().unwrap(), KeyState::Ready);
        let store_d = MemoryKeyStore::new();
        let d = svc(&dir, &store_d, "d");
        assert!(d.recover(&code).is_err());
        d.recover(&code2).unwrap();
    }

    #[test]
    fn a_commit_that_did_not_land_still_fails() {
        let (dir, store) = (MemoryDirectory::new(), MemoryKeyStore::new());
        let a = svc(&dir, &store, "a");
        setup_a(&a);
        dir.bump_epoch_before_next_commit();
        assert_eq!(
            a.regenerate_recovery(KdfParams::FLOOR).err(),
            Some(KeyError::Dir(DirError::Conflict))
        );
    }

    #[test]
    fn network_failure_surfaces_as_dir_network() {
        let (dir, store_a, store_b, _) = three();
        let (a, b) = (svc(&dir, &store_a, "a"), svc(&dir, &store_b, "b"));
        dir.set_failing(true);
        let net = Some(KeyError::Dir(DirError::Network));
        assert_eq!(a.first_setup(KdfParams::FLOOR).err(), net);
        assert_eq!(a.state().err(), net);
        dir.set_failing(false);
        setup_a(&a);
        b.request_approval().unwrap();
        dir.set_failing(true);
        assert_eq!(a.approve(&id("b")).err(), net);
        assert_eq!(a.pending().err(), net);
        assert_eq!(a.deny(&id("b")).err(), net);
        assert_eq!(a.remove_device(&id("b"), KdfParams::FLOOR).err(), net);
        assert_eq!(a.regenerate_recovery(KdfParams::FLOOR).err(), net);
        let code = RecoveryCode::generate().unwrap();
        assert_eq!(b.recover(&code).err(), net);
        assert_eq!(b.request_approval().err(), net);
        // A Ready device keeps working offline: the local keyring needs no directory.
        assert_eq!(a.state().unwrap(), KeyState::Ready);
        assert!(a.keyring().is_ok());
    }

    #[test]
    fn directory_never_holds_the_plain_keyring() {
        let (dir, store) = (MemoryDirectory::new(), MemoryKeyStore::new());
        let a = svc(&dir, &store, "a");
        setup_a(&a);
        let plain = a.keyring().unwrap().to_bytes();
        let wrapped = dir.wrapped_for(&id("a")).unwrap().unwrap();
        assert!(!wrapped.0.windows(plain.len()).any(|w| w == &plain[..]));
        let (_, for_recovery) = dir.recovery().unwrap().unwrap();
        assert!(!for_recovery.0.windows(plain.len()).any(|w| w == &plain[..]));
    }

    #[test]
    fn bundle_round_trips_and_rejects_junk() {
        let b = Bundle {
            epoch: 7,
            account: DeviceSecret::generate().unwrap(),
            rec_auth: Zeroizing::new([5; 32]),
            ring: Keyring::generate().unwrap(),
        };
        let back = Bundle::from_bytes(&b.to_bytes()).unwrap();
        assert_eq!(back.epoch, 7);
        assert_eq!(back.account.public(), b.account.public());
        assert_eq!(*back.rec_auth, [5; 32]);
        assert_eq!(back.ring.to_bytes(), b.ring.to_bytes());
        assert!(Bundle::from_bytes(&[]).is_err());
        assert!(Bundle::from_bytes(&b.to_bytes()[..BUNDLE_HEADER_LEN]).is_err());
        let mut bad = b.to_bytes().to_vec();
        bad[0] = 9;
        assert_eq!(
            Bundle::from_bytes(&bad).err(),
            Some(CryptoError::UnsupportedVersion(9))
        );
    }

    #[test]
    fn key_error_display_has_no_key_material() {
        assert_eq!(
            format!("{}", KeyError::LastDevice),
            "cannot remove the last device"
        );
        assert!(format!("{}", KeyError::Crypto(CryptoError::WrongKey)).starts_with("crypto: "));
    }
}
