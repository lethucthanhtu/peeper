//! The account keys behind [`SyncKeys`] (ADR-0051, decision A): `camdeck-sync`'s key service over
//! a key directory and this PC's secret store.
//!
//! The account key never leaves a device in the clear. The first device creates it and shows a
//! recovery code once; a new device asks to be approved and an existing device wraps the key for
//! it; the recovery code unlocks a device when no other is left. Only the device secret, the
//! keyring and this device's id are stored here, all in the OS secret store (Credential Manager
//! on Windows).
//!
//! Builds with a sync backend run this over [`crate::cloud::directory::SupabaseDirectory`];
//! other builds keep [`crate::sync_flow::NoKeys`]. Tests run it against `camdeck-sync`'s
//! in-memory directory and the mock Supabase server.

use std::sync::Arc;

use camdeck_core::ids::CredentialRef;
use camdeck_core::secret::{MAX_SECRET_BYTES, SecretError, SecretStore, SecretString};
use camdeck_sync::keys::{
    self, DeviceId, DirError, KeyDirectory, KeyError, KeyService, KeyState, LocalKeyStore,
};
use camdeck_sync::{CryptoError, KdfParams, RecoveryCode};
use secrecy::ExposeSecret as _;
use zeroize::Zeroizing;

use crate::sync_escrow::{Escrow, EscrowDirectory, EscrowMode};
use crate::sync_flow::{
    Account, DeviceRow, KeyAction, KeyDone, KeyOutcome, KeyView, PendingRow, RecoveryText,
    SyncError, SyncKeys,
};

/// Where this device's id is kept. Not secret, but it lives next to the keys it belongs to.
pub const DEVICE_ID_NAME: &str = "sync/device-id";

/// Prefix of every credential this module writes, so they are easy to find and clean up.
const REF_PREFIX: &str = "camdeck-sync/";

/// [`LocalKeyStore`] over the app's [`SecretStore`]. Bytes are stored hex-encoded.
pub struct SecretStoreKeys {
    store: Arc<dyn SecretStore>,
}

impl SecretStoreKeys {
    pub fn new(store: Arc<dyn SecretStore>) -> SecretStoreKeys {
        SecretStoreKeys { store }
    }

    fn credential(name: &str) -> CredentialRef {
        CredentialRef::new(format!("{REF_PREFIX}{name}"))
    }
}

impl LocalKeyStore for SecretStoreKeys {
    /// A missing entry is `Ok(None)`. A store that cannot be read, or an entry that is not ours,
    /// is an error: the key service must not take it for "nothing here" and start over.
    fn load(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, KeyError> {
        match self.store.get(&Self::credential(name)) {
            Ok(text) => hex::decode(text.expose_secret())
                .map(|bytes| Some(Zeroizing::new(bytes)))
                .map_err(|_| KeyError::Store),
            Err(SecretError::NotFound) => Ok(None),
            Err(e) => {
                tracing::warn!("sync key store unreadable: {e}");
                Err(KeyError::Store)
            }
        }
    }

    fn save(&self, name: &str, bytes: &[u8]) -> Result<(), KeyError> {
        if bytes.len() * 2 > MAX_SECRET_BYTES {
            return Err(KeyError::Store);
        }
        let text = SecretString::from(hex::encode(bytes));
        self.store
            .set(&Self::credential(name), &text)
            .map_err(|_| KeyError::Store)
    }

    fn delete(&self, name: &str) {
        match self.store.delete(&Self::credential(name)) {
            Ok(()) | Err(SecretError::NotFound) => {}
            Err(e) => tracing::warn!("sync key cleanup failed: {e}"),
        }
    }
}

/// [`SyncKeys`] backed by `camdeck-sync`'s key service, with escrow support.
pub struct DirectoryKeys {
    dir: Arc<dyn KeyDirectory>,
    store: Arc<dyn LocalKeyStore>,
    name: String,
    kdf: KdfParams,
    escrow: Option<Escrow>,
}

impl DirectoryKeys {
    /// Keys for this PC, shown as `name` in the device list. `kdf` is the recovery code's cost;
    /// use [`KdfParams::DEFAULT`] outside tests.
    pub fn new(
        dir: Arc<dyn KeyDirectory>,
        store: Arc<dyn LocalKeyStore>,
        name: String,
        kdf: KdfParams,
    ) -> DirectoryKeys {
        DirectoryKeys {
            dir,
            store,
            name,
            kdf,
            escrow: None,
        }
    }

    /// Turn escrow on for this PC. Without it the account is Strict and the Locked path is
    /// pairing only.
    pub fn with_escrow(mut self, dir: Arc<dyn EscrowDirectory>) -> Self {
        self.escrow = Some(Escrow::new(dir));
        self
    }

    /// The account's escrow mode: Easy while the server holds an escrow row, else Strict. Builds
    /// without escrow are always Strict.
    pub fn mode(&self) -> Result<EscrowMode, SyncError> {
        match &self.escrow {
            Some(escrow) => escrow.mode().map_err(|e| key_error(e.into())),
            None => Ok(EscrowMode::Strict),
        }
    }

    /// Switch the account to `mode` by making a new recovery code, see [`ModeChange`].
    ///
    /// Strict deletes the escrow row first, so a failed delete changes nothing, then rotates; the
    /// new code is never uploaded. Easy rotates, then stores the new code. The code in use cannot
    /// be read back on a Ready device, so Easy cannot just upload "the current code".
    pub fn set_mode(&self, mode: EscrowMode) -> Result<ModeChange, SyncError> {
        let escrow = self.escrow.as_ref().ok_or(SyncError::Unavailable)?;
        let (svc, _) = self.service()?;
        if mode == EscrowMode::Strict {
            escrow.remove().map_err(|e| key_error(e.into()))?;
        }
        let code = svc.regenerate_recovery(self.kdf).map_err(key_error)?;
        let escrowed = mode == EscrowMode::Easy && escrow.publish(&*self.dir, &code);
        tracing::info!("sync escrow mode set to {mode:?}");
        Ok(ModeChange {
            code: recovery_text(&code),
            escrowed,
        })
    }

    /// After the recovery code changed: keep an Easy account's escrow row in step with it, then
    /// hand the new code to the caller to show.
    fn rotated(&self, code: &RecoveryCode) -> KeyDone {
        if let Some(escrow) = &self.escrow {
            escrow.republish_if_easy(&*self.dir, code);
        }
        KeyDone::NewRecovery(recovery_text(code))
    }

    /// This device's id: a random UUID made on first use and kept in the secret store.
    fn device_id(&self) -> Result<DeviceId, SyncError> {
        if let Some(bytes) = self.store.load(DEVICE_ID_NAME).map_err(key_error)?
            && let Ok(id) = std::str::from_utf8(&bytes)
            && !id.is_empty()
        {
            return Ok(DeviceId(id.to_owned()));
        }
        let id = uuid::Uuid::new_v4().to_string();
        self.store
            .save(DEVICE_ID_NAME, id.as_bytes())
            .map_err(key_error)?;
        Ok(DeviceId(id))
    }

    fn service(&self) -> Result<(KeyService<'_>, DeviceId), SyncError> {
        let me = self.device_id()?;
        let svc = KeyService::new(&*self.dir, &*self.store, me.clone(), self.name.clone());
        Ok((svc, me))
    }
}

/// What [`DirectoryKeys::set_mode`] made: the new recovery code, to be shown once.
#[derive(Debug, PartialEq)]
pub struct ModeChange {
    /// The account's new recovery code. The old one no longer works.
    pub code: RecoveryText,
    /// The server holds `code` as the escrow. Always false for Strict; false for Easy means the
    /// upload failed, so show the code and offer to try again.
    pub escrowed: bool,
}

/// Longest device name shown, in characters.
pub const MAX_DEVICE_NAME_CHARS: usize = 64;

/// The device name to show in the device list: the Windows computer name, else "PC".
pub fn this_device_name() -> String {
    std::env::var("COMPUTERNAME")
        .ok()
        .map(|n| clean_device_name(&n))
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "PC".to_owned())
}

/// A device name as it may be shown: names come from the directory (any device on the account,
/// or the server itself, can set them), so control and bidi-override characters are dropped,
/// whitespace runs become one space, and the name is cut to [`MAX_DEVICE_NAME_CHARS`].
pub fn clean_device_name(raw: &str) -> String {
    let words: Vec<String> = raw
        .chars()
        .filter(|&c| !is_hidden_char(c))
        .collect::<String>()
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    let short: String = words
        .join(" ")
        .chars()
        .take(MAX_DEVICE_NAME_CHARS)
        .collect();
    short.trim_end().to_owned()
}

/// Control characters and the format characters that reorder or hide text.
fn is_hidden_char(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{061C}'
                | '\u{200B}'..='\u{200F}'
                | '\u{202A}'..='\u{202E}'
                | '\u{2060}'..='\u{2069}'
                | '\u{FEFF}'
        )
}

fn key_error(e: KeyError) -> SyncError {
    match e {
        KeyError::LastDevice => SyncError::LastDevice,
        KeyError::Dir(DirError::Network) => SyncError::Network,
        _ => SyncError::Key,
    }
}

fn recovery_text(code: &RecoveryCode) -> RecoveryText {
    RecoveryText::new(code.display().as_str().to_owned())
}

impl crate::record_sync::runner::KeyringSource for DirectoryKeys {
    fn keyring(&self) -> Result<camdeck_sync::Keyring, SyncError> {
        let (svc, _) = self.service()?;
        svc.keyring().map_err(key_error)
    }
}

impl SyncKeys for DirectoryKeys {
    fn prepare(&self, _: &Account) -> Result<KeyOutcome, SyncError> {
        let (svc, _) = self.service()?;
        match svc.state().map_err(key_error)? {
            KeyState::Ready => Ok(KeyOutcome::Ready),
            KeyState::NeedsSetup => {
                let code = svc.first_setup(self.kdf).map_err(key_error)?;
                tracing::info!("sync account created, this device holds the keys");
                // A new account starts Easy. Never done for an account that already exists.
                if let Some(escrow) = &self.escrow {
                    escrow.publish(&*self.dir, &code);
                }
                Ok(KeyOutcome::NewRecovery(recovery_text(&code)))
            }
            KeyState::AwaitingApproval { code, confirmed } => {
                Ok(KeyOutcome::AwaitingApproval { code, confirmed })
            }
            KeyState::Locked => {
                if let Some(escrow) = &self.escrow
                    && escrow.unlock(&svc, &*self.dir)
                {
                    return Ok(KeyOutcome::Ready);
                }
                svc.request_approval().map_err(key_error)?;
                tracing::info!("sync pairing requested from another device");
                match svc.state().map_err(key_error)? {
                    KeyState::AwaitingApproval { code, confirmed } => {
                        Ok(KeyOutcome::AwaitingApproval { code, confirmed })
                    }
                    _ => Ok(KeyOutcome::AwaitingApproval {
                        code: None,
                        confirmed: false,
                    }),
                }
            }
        }
    }

    fn view(&self, _: &Account) -> Result<KeyView, SyncError> {
        let (svc, me) = self.service()?;
        let pending = svc
            .pending()
            .map_err(key_error)?
            .into_iter()
            .map(|r| PendingRow {
                id: r.device.id.0,
                name: clean_device_name(&r.device.name),
                code: r.code,
            })
            .collect();
        let mut devices: Vec<DeviceRow> = self
            .dir
            .devices()
            .map_err(|e| key_error(e.into()))?
            .into_iter()
            .map(|d| DeviceRow {
                this_device: d.id == me,
                id: d.id.0,
                name: clean_device_name(&d.name),
            })
            .collect();
        devices.sort_by(|a, b| b.this_device.cmp(&a.this_device).then(a.name.cmp(&b.name)));
        Ok(KeyView { devices, pending })
    }

    fn act(&self, _: &Account, action: &KeyAction) -> Result<KeyDone, SyncError> {
        let (svc, _) = self.service()?;
        match action {
            KeyAction::Approve(id) => svc
                .approve(&DeviceId(id.clone()))
                .inspect(|()| tracing::info!("sync pairing approved"))
                .map(|()| KeyDone::Approved)
                .map_err(key_error),
            KeyAction::Deny(id) => svc
                .deny(&DeviceId(id.clone()))
                .inspect(|()| tracing::info!("sync pairing denied"))
                .map(|()| KeyDone::Denied)
                .map_err(key_error),
            KeyAction::Remove(id) => svc
                .remove_device(&DeviceId(id.clone()), self.kdf)
                .map(|code| self.rotated(&code))
                .map_err(key_error),
            KeyAction::ConfirmPairing => svc
                .confirm_pairing()
                .map(|()| KeyDone::PairingConfirmed)
                .map_err(key_error),
            KeyAction::RegenerateRecovery => svc
                .regenerate_recovery(self.kdf)
                .map(|code| self.rotated(&code))
                .map_err(key_error),
            KeyAction::Recover(text) => {
                let code = RecoveryCode::parse(text.expose_secret())
                    .map_err(|_| SyncError::BadRecoveryCode)?;
                match svc.recover(&code) {
                    Ok(()) => {
                        tracing::info!("sync recover with a typed code ok");
                        Ok(KeyDone::Recovered)
                    }
                    Err(KeyError::Crypto(CryptoError::BadRecoveryCode)) => {
                        tracing::warn!("sync recover refused: wrong recovery code");
                        Err(SyncError::BadRecoveryCode)
                    }
                    Err(e) => Err(key_error(e)),
                }
            }
        }
    }

    fn forget_local(&self) {
        if let Ok((svc, _)) = self.service() {
            svc.forget_local();
        }
    }

    fn forget_all_local(&self) {
        // Not through `service()`: that would make a device id just to delete it.
        for name in [
            DEVICE_ID_NAME,
            keys::KEYRING_NAME,
            keys::DEVICE_SECRET_NAME,
            keys::ACCOUNT_PIN_NAME,
            keys::PAIR_NONCE_NAME,
            keys::PAIR_APPROVER_NAME,
            keys::PAIR_CONFIRMED_NAME,
        ] {
            self.store.delete(name);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use camdeck_core::secret::InMemorySecretStore;
    use camdeck_sync::memory::{MemoryDirectory, MemoryKeyStore};

    fn account() -> Account {
        Account {
            email: "a@b.c".into(),
        }
    }

    fn device(dir: &Arc<MemoryDirectory>, name: &str) -> DirectoryKeys {
        DirectoryKeys::new(
            dir.clone(),
            Arc::new(MemoryKeyStore::new()),
            name.into(),
            KdfParams::FLOOR,
        )
    }

    fn first(dir: &Arc<MemoryDirectory>) -> (DirectoryKeys, RecoveryText) {
        let a = device(dir, "desk");
        match a.prepare(&account()).unwrap() {
            KeyOutcome::NewRecovery(code) => (a, code),
            other => panic!("expected a recovery code, got {other:?}"),
        }
    }

    fn waiting(keys: &DirectoryKeys) -> Option<String> {
        match keys.prepare(&account()).unwrap() {
            KeyOutcome::AwaitingApproval { code, .. } => code,
            other => panic!("expected to wait for approval, got {other:?}"),
        }
    }

    /// `b` asks, `a` sees the request (and answers it), `b` asks again and now shows the code.
    fn code_on_both(a: &DirectoryKeys, b: &DirectoryKeys) -> (String, String) {
        assert_eq!(
            waiting(b),
            None,
            "no code before the old device has answered"
        );
        let view = a.view(&account()).unwrap();
        assert_eq!(view.pending.len(), 1);
        assert_eq!(
            view.pending[0].code, None,
            "the new device has not shown it yet"
        );
        let code = waiting(b).expect("the new device shows the code once answered");
        let view = a.view(&account()).unwrap();
        assert_eq!(view.pending[0].code.as_deref(), Some(code.as_str()));
        (view.pending[0].id.clone(), code)
    }

    fn other_id(view: &KeyView) -> String {
        view.devices
            .iter()
            .find(|d| !d.this_device)
            .map(|d| d.id.clone())
            .unwrap()
    }

    #[test]
    fn forget_all_local_deletes_every_sync_entry_without_touching_the_network() {
        let dir = Arc::new(MemoryDirectory::new());
        let secrets = Arc::new(InMemorySecretStore::new());
        let dk = DirectoryKeys::new(
            dir.clone(),
            Arc::new(SecretStoreKeys::new(secrets.clone())),
            "desk".into(),
            KdfParams::FLOOR,
        );
        assert!(matches!(
            dk.prepare(&account()),
            Ok(KeyOutcome::NewRecovery(_))
        ));
        let names = [
            DEVICE_ID_NAME,
            keys::KEYRING_NAME,
            keys::DEVICE_SECRET_NAME,
            keys::ACCOUNT_PIN_NAME,
        ];
        let held = |name: &str| {
            secrets
                .get(&CredentialRef::new(format!("{REF_PREFIX}{name}")))
                .is_ok()
        };
        assert!(names.iter().all(|n| held(n)), "the account left entries");

        dk.forget_all_local();
        assert!(
            ![
                DEVICE_ID_NAME,
                keys::KEYRING_NAME,
                keys::DEVICE_SECRET_NAME,
                keys::ACCOUNT_PIN_NAME,
                keys::PAIR_NONCE_NAME,
                keys::PAIR_APPROVER_NAME,
                keys::PAIR_CONFIRMED_NAME,
            ]
            .iter()
            .any(|n| held(n)),
            "everything under camdeck-sync/ is gone"
        );
        // Doing it again, with nothing left, is fine and creates nothing.
        dk.forget_all_local();
        assert!(!held(DEVICE_ID_NAME));
    }

    #[test]
    fn the_first_device_creates_the_key_and_shows_a_recovery_code_once() {
        let dir = Arc::new(MemoryDirectory::new());
        let (a, code) = first(&dir);
        assert!(RecoveryCode::parse(code.reveal()).is_ok());
        assert_eq!(a.prepare(&account()), Ok(KeyOutcome::Ready));
        let view = a.view(&account()).unwrap();
        assert_eq!(view.devices.len(), 1);
        assert!(view.devices[0].this_device);
        assert_eq!(view.devices[0].name, "desk");
    }

    #[test]
    fn a_new_device_is_approved_from_the_old_one_after_matching_the_code() {
        let dir = Arc::new(MemoryDirectory::new());
        let (a, _) = first(&dir);
        let b = device(&dir, "laptop");
        let (id, code) = code_on_both(&a, &b);
        assert_eq!(
            waiting(&b),
            Some(code.clone()),
            "asking again keeps the same code"
        );
        assert_eq!(a.view(&account()).unwrap().pending[0].name, "laptop");
        assert_eq!(
            a.act(&account(), &KeyAction::Approve(id)),
            Ok(KeyDone::Approved)
        );
        assert_eq!(
            b.prepare(&account()),
            Ok(KeyOutcome::AwaitingApproval {
                code: Some(code),
                confirmed: false
            }),
            "approved, but this PC has not compared the codes yet"
        );
        assert_eq!(
            b.act(&account(), &KeyAction::ConfirmPairing),
            Ok(KeyDone::PairingConfirmed)
        );
        assert_eq!(b.prepare(&account()), Ok(KeyOutcome::Ready));
        let view = b.view(&account()).unwrap();
        assert_eq!(view.devices.len(), 2);
        assert!(view.devices[0].this_device, "this PC is listed first");
        assert!(view.pending.is_empty());
    }

    #[test]
    fn a_denied_device_keeps_waiting_for_a_new_request() {
        let dir = Arc::new(MemoryDirectory::new());
        let (a, _) = first(&dir);
        let b = device(&dir, "laptop");
        waiting(&b);
        let id = a.view(&account()).unwrap().pending[0].id.clone();
        assert_eq!(a.act(&account(), &KeyAction::Deny(id)), Ok(KeyDone::Denied));
        assert!(a.view(&account()).unwrap().pending.is_empty());
        waiting(&b);
    }

    #[test]
    fn the_recovery_code_unlocks_a_device_when_no_other_is_left() {
        let dir = Arc::new(MemoryDirectory::new());
        let (_a, code) = first(&dir);
        let c = device(&dir, "new pc");
        waiting(&c);
        let wrong = SecretString::from("not a code".to_owned());
        assert_eq!(
            c.act(&account(), &KeyAction::Recover(wrong)),
            Err(SyncError::BadRecoveryCode)
        );
        let other = RecoveryCode::generate().unwrap();
        let other = SecretString::from(other.display().as_str().to_owned());
        assert_eq!(
            c.act(&account(), &KeyAction::Recover(other)),
            Err(SyncError::BadRecoveryCode),
            "a well-formed but wrong code"
        );
        let right = SecretString::from(code.reveal().to_owned());
        assert_eq!(
            c.act(&account(), &KeyAction::Recover(right)),
            Ok(KeyDone::Recovered)
        );
        assert_eq!(c.prepare(&account()), Ok(KeyOutcome::Ready));
    }

    #[test]
    fn a_regenerated_recovery_code_replaces_the_old_one() {
        let dir = Arc::new(MemoryDirectory::new());
        let (a, old) = first(&dir);
        let new = match a.act(&account(), &KeyAction::RegenerateRecovery) {
            Ok(KeyDone::NewRecovery(code)) => code,
            other => panic!("expected a new code, got {other:?}"),
        };
        assert_ne!(new, old);
        let c = device(&dir, "new pc");
        waiting(&c);
        let old = SecretString::from(old.reveal().to_owned());
        assert_eq!(
            c.act(&account(), &KeyAction::Recover(old)),
            Err(SyncError::BadRecoveryCode)
        );
        let new = SecretString::from(new.reveal().to_owned());
        assert_eq!(
            c.act(&account(), &KeyAction::Recover(new)),
            Ok(KeyDone::Recovered)
        );
    }

    #[test]
    fn a_removed_device_is_gone_and_the_last_one_stays() {
        let dir = Arc::new(MemoryDirectory::new());
        let (a, _) = first(&dir);
        let b = device(&dir, "laptop");
        let (id, _) = code_on_both(&a, &b);
        a.act(&account(), &KeyAction::Approve(id)).unwrap();
        b.act(&account(), &KeyAction::ConfirmPairing).unwrap();
        assert_eq!(b.prepare(&account()), Ok(KeyOutcome::Ready));
        let b_id = other_id(&a.view(&account()).unwrap());
        let new = match a.act(&account(), &KeyAction::Remove(b_id)) {
            Ok(KeyDone::NewRecovery(code)) => code,
            other => panic!("removing shows a new recovery code, got {other:?}"),
        };
        assert!(!new.reveal().is_empty());
        let view = a.view(&account()).unwrap();
        assert_eq!(view.devices.len(), 1);
        let me = view.devices[0].id.clone();
        assert_eq!(
            a.act(&account(), &KeyAction::Remove(me)),
            Err(SyncError::LastDevice)
        );
    }

    #[test]
    fn an_unreachable_directory_is_a_network_error() {
        let dir = Arc::new(MemoryDirectory::new());
        let b = device(&dir, "laptop");
        dir.set_failing(true);
        assert_eq!(b.prepare(&account()), Err(SyncError::Network));
        dir.set_failing(false);
        let (a, _) = first(&dir);
        dir.set_failing(true);
        assert_eq!(a.view(&account()), Err(SyncError::Network));
        assert_eq!(
            a.act(&account(), &KeyAction::RegenerateRecovery),
            Err(SyncError::Network)
        );
    }

    #[test]
    fn sign_out_forgets_the_keyring_and_this_pc_comes_back_while_it_is_still_listed() {
        let dir = Arc::new(MemoryDirectory::new());
        let store = Arc::new(MemoryKeyStore::new());
        let a = DirectoryKeys::new(dir.clone(), store.clone(), "desk".into(), KdfParams::FLOOR);
        a.prepare(&account()).unwrap();
        let id = store.load(DEVICE_ID_NAME).unwrap().unwrap();
        a.forget_local();
        assert!(
            store
                .load(camdeck_sync::keys::KEYRING_NAME)
                .unwrap()
                .is_none()
        );
        assert_eq!(store.load(DEVICE_ID_NAME).unwrap().unwrap(), id);
        assert_eq!(
            a.prepare(&account()),
            Ok(KeyOutcome::Ready),
            "the directory still holds this PC's wrap"
        );
    }

    #[test]
    fn the_secret_store_adapter_round_trips_bytes_under_its_own_prefix() {
        let inner = Arc::new(InMemorySecretStore::new());
        let keys = SecretStoreKeys::new(inner.clone());
        assert!(keys.load("sync/keyring").unwrap().is_none());
        keys.save("sync/keyring", &[0, 1, 254, 255]).unwrap();
        assert_eq!(
            &*keys.load("sync/keyring").unwrap().unwrap(),
            &[0, 1, 254, 255]
        );
        assert!(
            inner
                .get(&CredentialRef::new("camdeck-sync/sync/keyring"))
                .is_ok()
        );
        keys.delete("sync/keyring");
        keys.delete("sync/keyring");
        assert!(keys.load("sync/keyring").unwrap().is_none());
        assert_eq!(
            keys.save("big", &vec![7; MAX_SECRET_BYTES]),
            Err(KeyError::Store),
            "too large for Credential Manager"
        );
    }

    #[test]
    fn the_whole_flow_runs_over_the_secret_store_adapter() {
        let dir = Arc::new(MemoryDirectory::new());
        let store = Arc::new(SecretStoreKeys::new(Arc::new(InMemorySecretStore::new())));
        let a = DirectoryKeys::new(dir, store, "desk".into(), KdfParams::FLOOR);
        assert!(matches!(
            a.prepare(&account()),
            Ok(KeyOutcome::NewRecovery(_))
        ));
        assert_eq!(a.prepare(&account()), Ok(KeyOutcome::Ready));
    }

    /// A secret store that cannot be read at all (locked, broken, access denied).
    struct BrokenStore;

    impl SecretStore for BrokenStore {
        fn get(&self, _: &CredentialRef) -> Result<SecretString, SecretError> {
            Err(SecretError::Unavailable("locked".into()))
        }
        fn set(&self, _: &CredentialRef, _: &SecretString) -> Result<(), SecretError> {
            Err(SecretError::Unavailable("locked".into()))
        }
        fn delete(&self, _: &CredentialRef) -> Result<(), SecretError> {
            Ok(())
        }
    }

    #[test]
    fn an_unreadable_store_is_an_error_and_never_starts_first_setup() {
        let keys = SecretStoreKeys::new(Arc::new(BrokenStore));
        assert_eq!(keys.load("sync/keyring"), Err(KeyError::Store));
        let inner = Arc::new(InMemorySecretStore::new());
        inner
            .set(
                &CredentialRef::new("camdeck-sync/sync/keyring"),
                &SecretString::from("not hex".to_owned()),
            )
            .unwrap();
        assert_eq!(
            SecretStoreKeys::new(inner).load("sync/keyring"),
            Err(KeyError::Store),
            "an entry that is not ours is not \"nothing saved\""
        );
        let dir = Arc::new(MemoryDirectory::new());
        let a = DirectoryKeys::new(
            dir.clone(),
            Arc::new(SecretStoreKeys::new(Arc::new(BrokenStore))),
            "desk".into(),
            KdfParams::FLOOR,
        );
        assert!(a.prepare(&account()).is_err());
        let (b, _) = first(&dir);
        assert_eq!(
            b.view(&account()).unwrap().devices.len(),
            1,
            "the broken device created no account key of its own"
        );
    }

    #[test]
    fn the_device_name_is_never_empty() {
        assert!(!this_device_name().is_empty());
    }

    #[test]
    fn device_names_lose_hidden_characters_and_are_capped() {
        assert_eq!(clean_device_name("  desk \t PC\n"), "desk PC");
        assert_eq!(
            clean_device_name("evil\u{202E}gpj.exe\u{200B}\u{0007}"),
            "evilgpj.exe"
        );
        assert_eq!(clean_device_name("\u{2066}\u{FEFF}\u{061C}"), "");
        let long = "x".repeat(500);
        assert_eq!(
            clean_device_name(&long).chars().count(),
            MAX_DEVICE_NAME_CHARS
        );
        let wide = "é".repeat(100);
        assert_eq!(
            clean_device_name(&wide).chars().count(),
            MAX_DEVICE_NAME_CHARS,
            "the cap counts characters, not bytes"
        );
    }

    #[test]
    fn names_from_the_directory_are_cleaned_before_they_are_shown() {
        let dir = Arc::new(MemoryDirectory::new());
        let (a, _) = first(&dir);
        let b = device(&dir, "lap\u{202E}top\u{0000}");
        waiting(&b);
        assert_eq!(a.view(&account()).unwrap().pending[0].name, "laptop");
    }
}
