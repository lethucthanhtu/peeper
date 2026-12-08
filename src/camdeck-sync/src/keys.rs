//! Account key management: which device holds the keyring, how a new device gets it, and how the
//! account is recovered. Pure logic over two seams, so it runs against in-memory doubles in tests.
//!
//! - [`KeyDirectory`] is the server side. It sees public keys, pairing requests and wrapped
//!   (encrypted) keyrings, never a plain key. It is trusted for availability and for the device
//!   list, not for confidentiality.
//! - [`LocalKeyStore`] is this device's secret store (Credential Manager, Android Keystore, iOS
//!   Keychain). It holds the device secret key and the account keyring.
//!
//! # Flows
//!
//! - First device: [`KeyService::first_setup`] makes the keyring, wraps it for this device and for
//!   a fresh recovery code, and returns the code once.
//! - New device: [`KeyService::request_approval`] posts its public key and returns a short pairing
//!   code. The user compares it with the code [`KeyService::pending`] shows on an old device, then
//!   calls [`KeyService::approve`], which wraps the keyring for the new device. The new device
//!   picks the wrap up in [`KeyService::state`].
//! - No old device left: [`KeyService::recover`] with the recovery code.
//! - Removing a device: [`KeyService::remove_device`] rotates the keyring and re-wraps it for
//!   every remaining device and the recovery recipient. The removed device keeps only old keys.
//!
//! Call [`KeyService::state`] on start and on every sync round: it also picks up a keyring that
//! another device rotated. [`KeyService::keyring`] is local and makes no network call.

use zeroize::Zeroizing;

use crate::device::{
    DevicePublic, DeviceSecret, WrappedKeyring, pairing_code, unwrap_with, wrap_for,
};
use crate::error::CryptoError;
use crate::keyring::Keyring;
use crate::recovery::{
    KdfParams, RecoveryCode, RecoveryRecipient, recovery_secret, recovery_setup,
};

/// Name under which the device secret key is kept in the [`LocalKeyStore`].
pub const DEVICE_SECRET_NAME: &str = "sync/device-key";
/// Name under which the account keyring is kept in the [`LocalKeyStore`].
pub const KEYRING_NAME: &str = "sync/keyring";

/// Stable id of one device in the account (chosen by the app, for example a random UUID).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DeviceId(pub String);

/// A device as the directory knows it. Public data only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceInfo {
    /// Stable id.
    pub id: DeviceId,
    /// Name the user gave it, shown in the device list.
    pub name: String,
    /// The device's X25519 public key.
    pub public: DevicePublic,
}

/// A device waiting for approval.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalRequest {
    /// The device that asked.
    pub device: DeviceInfo,
    /// Its pairing code (`ABCD-EFGH`). [`KeyService::pending`] recomputes it from the public key.
    pub code: String,
}

/// Directory failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum DirError {
    /// The directory could not be reached.
    #[error("key directory unreachable")]
    Network,
    /// The device or request does not exist.
    #[error("not found in the key directory")]
    NotFound,
}

/// The server side of key management.
pub trait KeyDirectory: Send + Sync {
    /// All approved devices.
    fn devices(&self) -> Result<Vec<DeviceInfo>, DirError>;
    /// Register an approved device (replaces one with the same id) and clear its pending request.
    fn add_device(&self, d: DeviceInfo) -> Result<(), DirError>;
    /// Remove a device, its wrapped keyring and its pending request.
    fn remove_device(&self, id: &DeviceId) -> Result<(), DirError>;
    /// Ask for approval.
    fn request_approval(&self, d: DeviceInfo) -> Result<(), DirError>;
    /// Devices waiting for approval.
    fn pending(&self) -> Result<Vec<ApprovalRequest>, DirError>;
    /// Drop a pending request.
    fn deny(&self, id: &DeviceId) -> Result<(), DirError>;
    /// Store the keyring wrapped for a device; replaces the previous one.
    fn put_wrapped(&self, to: &DeviceId, w: WrappedKeyring) -> Result<(), DirError>;
    /// The keyring wrapped for a device, if any.
    fn wrapped_for(&self, id: &DeviceId) -> Result<Option<WrappedKeyring>, DirError>;
    /// The recovery recipient and the keyring wrapped for it, if any.
    fn recovery(&self) -> Result<Option<(RecoveryRecipient, WrappedKeyring)>, DirError>;
    /// Replace the recovery recipient. Replacing makes the previous recovery code useless.
    fn set_recovery(&self, r: RecoveryRecipient, w: WrappedKeyring) -> Result<(), DirError>;
    /// True once any device or recovery wrap exists.
    fn has_account_key(&self) -> Result<bool, DirError>;
}

/// This device's secret store.
pub trait LocalKeyStore: Send + Sync {
    /// The bytes saved under `name`, if any.
    fn load(&self, name: &str) -> Option<Zeroizing<Vec<u8>>>;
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
    /// This device asked for approval and shows this code.
    AwaitingApproval {
        /// The pairing code to compare on the approving device.
        code: String,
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
        match self.store.load(DEVICE_SECRET_NAME) {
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

    fn local_keyring(&self) -> Result<Option<Keyring>, KeyError> {
        match self.store.load(KEYRING_NAME) {
            Some(bytes) => Ok(Some(Keyring::from_bytes(&bytes)?)),
            None => Ok(None),
        }
    }

    fn save_keyring(&self, ring: &Keyring) -> Result<(), KeyError> {
        self.store.save(KEYRING_NAME, &ring.to_bytes())
    }

    /// Adopt a keyring another device rotated for us. Best effort: failures keep the local one,
    /// and an older keyring (a rolled-back directory) is ignored.
    fn refresh(&self, local: &Keyring) {
        let Ok(Some(secret)) = self.existing_secret() else {
            return;
        };
        let Ok(Some(wrapped)) = self.dir.wrapped_for(&self.me) else {
            return;
        };
        let Ok(ring) = unwrap_with(&secret, &wrapped) else {
            return;
        };
        if ring.current_id() > local.current_id() {
            let _ = self.save_keyring(&ring);
        }
    }

    /// Where this device stands. Also adopts a keyring waiting for this device (approval or
    /// rotation).
    pub fn state(&self) -> Result<KeyState, KeyError> {
        if let Some(local) = self.local_keyring()? {
            self.refresh(&local);
            return Ok(KeyState::Ready);
        }
        let secret = self.existing_secret()?;
        if let Some(secret) = &secret
            && let Some(wrapped) = self.dir.wrapped_for(&self.me)?
        {
            let ring = unwrap_with(secret, &wrapped)?;
            self.dir.add_device(self.info(secret))?;
            self.save_keyring(&ring)?;
            return Ok(KeyState::Ready);
        }
        if !self.dir.has_account_key()? {
            return Ok(KeyState::NeedsSetup);
        }
        if let Some(secret) = &secret
            && self.dir.pending()?.iter().any(|r| r.device.id == self.me)
        {
            return Ok(KeyState::AwaitingApproval {
                code: pairing_code(&secret.public()),
            });
        }
        Ok(KeyState::Locked)
    }

    /// Create the account key on the first device and return the recovery code, to be shown once.
    ///
    /// Order is chosen so that a failure half way heals: all crypto first, then the directory
    /// writes (device, own wrap, recovery), then the local save. If the recovery write or the
    /// local save fails, [`KeyService::state`] still reaches `Ready` and
    /// [`KeyService::regenerate_recovery`] issues a code.
    pub fn first_setup(&self, params: KdfParams) -> Result<RecoveryCode, KeyError> {
        if self.local_keyring()?.is_some() || self.dir.has_account_key()? {
            return Err(KeyError::AlreadySetUp);
        }
        let secret = self.secret()?;
        let ring = Keyring::generate()?;
        let code = RecoveryCode::generate()?;
        let recipient = recovery_setup(&code, 1, params)?;
        let own = wrap_for(&secret.public(), &ring)?;
        let for_recovery = wrap_for(&recipient.public, &ring)?;
        self.dir.add_device(self.info(&secret))?;
        self.dir.put_wrapped(&self.me, own)?;
        self.dir.set_recovery(recipient, for_recovery)?;
        self.save_keyring(&ring)?;
        Ok(code)
    }

    /// Ask an old device for the key. Returns the pairing code to show on this device.
    pub fn request_approval(&self) -> Result<String, KeyError> {
        if self.local_keyring()?.is_some() {
            return Err(KeyError::AlreadySetUp);
        }
        let secret = self.secret()?;
        self.dir.request_approval(self.info(&secret))?;
        Ok(pairing_code(&secret.public()))
    }

    /// Devices waiting for approval. The code of each is recomputed from its public key, so a
    /// directory cannot show a code that differs from what the new device displays.
    pub fn pending(&self) -> Result<Vec<ApprovalRequest>, KeyError> {
        self.keyring()?;
        Ok(self
            .dir
            .pending()?
            .into_iter()
            .map(|r| ApprovalRequest {
                code: pairing_code(&r.device.public),
                device: r.device,
            })
            .collect())
    }

    /// Approve a pending device after the user confirmed its code: wrap the keyring for it and
    /// add it.
    pub fn approve(&self, request: &DeviceId) -> Result<(), KeyError> {
        let ring = self.keyring()?;
        let device = self
            .dir
            .pending()?
            .into_iter()
            .map(|r| r.device)
            .find(|d| &d.id == request)
            .ok_or(DirError::NotFound)?;
        let wrapped = wrap_for(&device.public, &ring)?;
        self.dir.add_device(device)?;
        self.dir.put_wrapped(request, wrapped)?;
        Ok(())
    }

    /// Refuse a pending device.
    pub fn deny(&self, request: &DeviceId) -> Result<(), KeyError> {
        self.keyring()?;
        self.dir.deny(request)?;
        Ok(())
    }

    /// Recover the account on this device with the recovery code. Does not rotate the key.
    pub fn recover(&self, code: &RecoveryCode) -> Result<(), KeyError> {
        let (recipient, wrapped) = self.dir.recovery()?.ok_or(DirError::NotFound)?;
        let secret = recovery_secret(code, &recipient)?;
        let ring = unwrap_with(&secret, &wrapped)?;
        let own = self.secret()?;
        let for_me = wrap_for(&own.public(), &ring)?;
        self.dir.add_device(self.info(&own))?;
        self.dir.put_wrapped(&self.me, for_me)?;
        self.save_keyring(&ring)?;
        Ok(())
    }

    /// Remove a device and rotate the account key so it cannot read data sealed from now on. The
    /// new keyring is wrapped for every remaining device and for the recovery recipient.
    /// Removing the only device is refused with `LastDevice`. Removing this device signs it out.
    pub fn remove_device(&self, id: &DeviceId) -> Result<(), KeyError> {
        let mut next = self.keyring()?;
        let devices = self.dir.devices()?;
        if !devices.iter().any(|d| &d.id == id) {
            return Err(DirError::NotFound.into());
        }
        let remaining: Vec<&DeviceInfo> = devices.iter().filter(|d| &d.id != id).collect();
        if remaining.is_empty() {
            return Err(KeyError::LastDevice);
        }
        next.rotate()?;
        for device in remaining {
            self.dir
                .put_wrapped(&device.id, wrap_for(&device.public, &next)?)?;
        }
        if let Some((recipient, _)) = self.dir.recovery()? {
            let wrapped = wrap_for(&recipient.public, &next)?;
            self.dir.set_recovery(recipient, wrapped)?;
        }
        self.dir.remove_device(id)?;
        if *id == self.me {
            self.forget_local();
        } else {
            self.save_keyring(&next)?;
        }
        Ok(())
    }

    /// Make a new recovery code. It replaces the old recipient, so the old code stops working.
    pub fn regenerate_recovery(&self, params: KdfParams) -> Result<RecoveryCode, KeyError> {
        let ring = self.keyring()?;
        let id = match self.dir.recovery()? {
            Some((old, _)) => old.id.wrapping_add(1),
            None => 1,
        };
        let code = RecoveryCode::generate()?;
        let recipient = recovery_setup(&code, id, params)?;
        let wrapped = wrap_for(&recipient.public, &ring)?;
        self.dir.set_recovery(recipient, wrapped)?;
        Ok(code)
    }

    /// The account keyring from the local store. No network call; `NotReady` if there is none.
    pub fn keyring(&self) -> Result<Keyring, KeyError> {
        self.local_keyring()?.ok_or(KeyError::NotReady)
    }

    /// Sign out: delete the local keyring and keep the device secret. If the directory still holds
    /// a wrap for this device, the next [`KeyService::state`] restores it.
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

    /// Account with device "a" set up; returns the recovery code.
    fn setup_a(a: &KeyService) -> RecoveryCode {
        a.first_setup(KdfParams::FLOOR).unwrap()
    }

    /// Approve device "b" from "a".
    fn pair(a: &KeyService, b: &KeyService) {
        b.request_approval().unwrap();
        a.approve(&id("b")).unwrap();
        assert_eq!(b.state().unwrap(), KeyState::Ready);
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
        assert!(store.load(KEYRING_NAME).is_some());
        assert!(store.load(DEVICE_SECRET_NAME).is_some());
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
        assert!(store.load(KEYRING_NAME).is_none());
    }

    #[test]
    fn second_device_is_approved_with_matching_codes_and_shares_data() {
        let (dir, store_a, store_b, _) = three();
        let (a, b) = (svc(&dir, &store_a, "a"), svc(&dir, &store_b, "b"));
        setup_a(&a);
        assert_eq!(b.state().unwrap(), KeyState::Locked);
        let shown_on_b = b.request_approval().unwrap();
        assert_eq!(
            b.state().unwrap(),
            KeyState::AwaitingApproval {
                code: shown_on_b.clone()
            }
        );
        let pending = a.pending().unwrap();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].device.id, id("b"));
        assert_eq!(pending[0].code, shown_on_b);
        a.approve(&id("b")).unwrap();
        assert!(a.pending().unwrap().is_empty());
        assert_eq!(b.state().unwrap(), KeyState::Ready);
        assert_eq!(dir.devices().unwrap().len(), 2);
        let from_a = a.keyring().unwrap().seal(AAD, b"from a").unwrap();
        let from_b = b.keyring().unwrap().seal(AAD, b"from b").unwrap();
        assert_eq!(b.keyring().unwrap().open(AAD, &from_a).unwrap(), b"from a");
        assert_eq!(a.keyring().unwrap().open(AAD, &from_b).unwrap(), b"from b");
    }

    #[test]
    fn pending_recomputes_the_code_from_the_public_key() {
        let (dir, store_a, store_b, _) = three();
        let (a, b) = (svc(&dir, &store_a, "a"), svc(&dir, &store_b, "b"));
        setup_a(&a);
        let honest = b.request_approval().unwrap();
        dir.forge_pending_code(&id("b"), "ZZZZ-ZZZZ");
        assert_eq!(a.pending().unwrap()[0].code, honest);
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
        assert!(matches!(
            b.state().unwrap(),
            KeyState::AwaitingApproval { .. }
        ));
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
        assert_eq!(
            c.recover(&old).err(),
            Some(KeyError::Crypto(CryptoError::BadRecoveryCode))
        );
        c.recover(&new).unwrap();
        assert_eq!(c.state().unwrap(), KeyState::Ready);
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
        c.request_approval().unwrap();
        a.approve(&id("c")).unwrap();
        assert_eq!(c.state().unwrap(), KeyState::Ready);

        let before = a.keyring().unwrap().seal(AAD, b"before").unwrap();
        let b_old_ring = b.keyring().unwrap();
        a.remove_device(&id("b")).unwrap();

        let ring_a = a.keyring().unwrap();
        assert_eq!(ring_a.current_id(), KeyId(2));
        let after = ring_a.seal(AAD, b"after").unwrap();
        // The removed device keeps its old keys: old data opens, new data does not.
        assert_eq!(b_old_ring.open(AAD, &before).unwrap(), b"before");
        assert_eq!(
            b_old_ring.open(AAD, &after).err(),
            Some(CryptoError::UnknownKey(KeyId(2)))
        );
        // The directory forgot it and has nothing to hand it, so its state() cannot refresh.
        assert!(dir.wrapped_for(&id("b")).unwrap().is_none());
        assert_eq!(dir.devices().unwrap().len(), 2);
        assert_eq!(b.state().unwrap(), KeyState::Ready);
        assert_eq!(b.keyring().unwrap().current_id(), KeyId(1));
        // The sender still reads old data; the other device picks up the rotation in state().
        assert_eq!(ring_a.open(AAD, &before).unwrap(), b"before");
        assert_eq!(c.state().unwrap(), KeyState::Ready);
        assert_eq!(c.keyring().unwrap().current_id(), KeyId(2));
        assert_eq!(c.keyring().unwrap().open(AAD, &after).unwrap(), b"after");
        // The existing recovery code still works and yields the rotated keyring.
        let store_d = MemoryKeyStore::new();
        let d = svc(&dir, &store_d, "d");
        d.recover(&code).unwrap();
        assert_eq!(d.keyring().unwrap().open(AAD, &after).unwrap(), b"after");
    }

    #[test]
    fn removed_device_signed_out_is_locked() {
        let (dir, store_a, store_b, _) = three();
        let (a, b) = (svc(&dir, &store_a, "a"), svc(&dir, &store_b, "b"));
        setup_a(&a);
        pair(&a, &b);
        a.remove_device(&id("b")).unwrap();
        b.forget_local();
        assert_eq!(b.state().unwrap(), KeyState::Locked);
    }

    #[test]
    fn removing_the_only_device_is_refused() {
        let (dir, store) = (MemoryDirectory::new(), MemoryKeyStore::new());
        let a = svc(&dir, &store, "a");
        setup_a(&a);
        assert_eq!(a.remove_device(&id("a")).err(), Some(KeyError::LastDevice));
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
            a.remove_device(&id("zz")).err(),
            Some(KeyError::Dir(DirError::NotFound))
        );
    }

    #[test]
    fn a_device_can_remove_itself_when_others_remain() {
        let (dir, store_a, store_b, _) = three();
        let (a, b) = (svc(&dir, &store_a, "a"), svc(&dir, &store_b, "b"));
        setup_a(&a);
        pair(&a, &b);
        a.remove_device(&id("a")).unwrap();
        assert_eq!(a.keyring().err(), Some(KeyError::NotReady));
        assert_eq!(b.state().unwrap(), KeyState::Ready);
        assert_eq!(b.keyring().unwrap().current_id(), KeyId(2));
        assert_eq!(dir.devices().unwrap().len(), 1);
    }

    #[test]
    fn forget_local_then_state_restores_from_the_waiting_wrap() {
        let (dir, store) = (MemoryDirectory::new(), MemoryKeyStore::new());
        let a = svc(&dir, &store, "a");
        setup_a(&a);
        a.forget_local();
        assert_eq!(a.keyring().err(), Some(KeyError::NotReady));
        assert!(store.load(DEVICE_SECRET_NAME).is_some());
        assert_eq!(a.state().unwrap(), KeyState::Ready);
        assert!(a.keyring().is_ok());
    }

    #[test]
    fn a_rolled_back_wrap_does_not_downgrade_the_local_keyring() {
        let (dir, store_a, store_b, _) = three();
        let (a, b) = (svc(&dir, &store_a, "a"), svc(&dir, &store_b, "b"));
        setup_a(&a);
        pair(&a, &b);
        let old_wrap = dir.wrapped_for(&id("b")).unwrap().unwrap();
        let mut ring = a.keyring().unwrap();
        ring.rotate().unwrap();
        let b_secret =
            DeviceSecret::from_bytes(&store_b.load(DEVICE_SECRET_NAME).unwrap()).unwrap();
        dir.put_wrapped(&id("b"), wrap_for(&b_secret.public(), &ring).unwrap())
            .unwrap();
        assert_eq!(b.state().unwrap(), KeyState::Ready);
        assert_eq!(b.keyring().unwrap().current_id(), KeyId(2));
        dir.put_wrapped(&id("b"), old_wrap).unwrap();
        assert_eq!(b.state().unwrap(), KeyState::Ready);
        assert_eq!(b.keyring().unwrap().current_id(), KeyId(2));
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
        assert_eq!(a.remove_device(&id("b")).err(), net);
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
    fn key_error_display_has_no_key_material() {
        assert_eq!(
            format!("{}", KeyError::LastDevice),
            "cannot remove the last device"
        );
        assert!(format!("{}", KeyError::Crypto(CryptoError::WrongKey)).starts_with("crypto: "));
    }
}
