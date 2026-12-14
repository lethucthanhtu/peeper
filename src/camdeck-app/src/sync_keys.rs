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

use std::sync::{Arc, Mutex};

use camdeck_core::ids::CredentialRef;
use camdeck_core::secret::{MAX_SECRET_BYTES, SecretError, SecretStore, SecretString};
use camdeck_core::sync::lock;
use camdeck_sync::keys::{
    self, DeviceId, DirError, KeyDirectory, KeyError, KeyService, KeyState, LocalKeyStore,
};
use camdeck_sync::{CryptoError, KdfParams, RecoveryCode};
use secrecy::ExposeSecret as _;
use zeroize::Zeroizing;

use crate::sync_escrow::{Escrow, EscrowDirectory, EscrowMode, EscrowStatus, Prep, Rotation};
use crate::sync_flow::{
    Account, DeviceRow, KeyAction, KeyDone, KeyOutcome, KeyView, PendingRow, RecoveryText,
    SyncError, SyncKeys,
};
use crate::sync_mode;

mod devices;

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
    /// How the last change of the recovery code left the escrow, see [`Self::escrow_status`].
    last_escrow: Mutex<EscrowStatus>,
    /// Counts the times this PC forgot the account (sign-out). A switch that started before one
    /// must not mark the next account Strict, see [`Self::confirm_strict`].
    session: Mutex<u64>,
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
            last_escrow: Mutex::new(EscrowStatus::NotUsed),
            session: Mutex::new(0),
        }
    }

    /// Turn escrow on for this PC. Without it the account is Strict and the Locked path is
    /// pairing only.
    pub fn with_escrow(mut self, dir: Arc<dyn EscrowDirectory>) -> Self {
        self.escrow = Some(Escrow::new(dir));
        self
    }

    /// The account's escrow mode: Easy while the server holds an escrow row that holds the live
    /// recovery code, else Strict. A row that is garbage, stale or holds another code does not
    /// count (the server controls the row, so it is never trusted as a switch). Builds without
    /// escrow are always Strict.
    ///
    /// Each call costs one `escrow_read` and one `recovery` read from their 20-per-hour budgets
    /// and an Argon2id run, so the UI must call it once, keep the answer and refresh it only
    /// after a mode change. Anything that gates a local, security-relevant decision on it (the
    /// camera-password gate of decision 2A) must rest on local authenticated state instead: the
    /// answer comes from the server. The server may only close that gate: an Easy answer clears
    /// the local Strict flag (the code is on the server, so this PC no longer vouches for Strict),
    /// and a Strict answer never sets it.
    pub fn mode(&self) -> Result<EscrowMode, SyncError> {
        let mode = match &self.escrow {
            Some(escrow) => escrow.mode(&*self.dir).map_err(|e| key_error(e.into()))?,
            None => EscrowMode::Strict,
        };
        if mode == EscrowMode::Easy {
            sync_mode::clear_strict(&*self.store);
        }
        Ok(mode)
    }

    /// How the last new recovery code (a new account, a regenerated code, a removed device or
    /// [`Self::set_mode`]) left the escrow. `NotStored` means the account was meant to be Easy
    /// but the server does not hold the new code, so the UI shows the code and offers a retry.
    pub fn escrow_status(&self) -> EscrowStatus {
        *lock(&self.last_escrow)
    }

    /// May camera passwords of `account` sync from this PC? Local state only, see [`sync_mode`].
    pub fn secret_sync_allowed(&self, account: &Account) -> bool {
        sync_mode::secret_sync_allowed(&*self.store, account)
    }

    fn current_session(&self) -> u64 {
        *lock(&self.session)
    }

    /// Marks `account` Strict, unless this PC forgot the account since `session` began. The check
    /// and the write happen under one lock, so a sign-out cannot slip between them.
    fn confirm_strict(&self, session: u64, account: &Account) {
        let now = lock(&self.session);
        if *now == session {
            sync_mode::mark_strict(&*self.store, account);
        }
    }

    /// This PC forgets the account: ends the session (a switch still running will not mark
    /// anything), closes the camera-password gate and forgets how the escrow was left.
    fn end_session(&self) {
        let mut session = lock(&self.session);
        *session += 1;
        sync_mode::clear_strict(&*self.store);
        self.record(EscrowStatus::NotUsed);
    }

    fn record(&self, status: EscrowStatus) {
        *lock(&self.last_escrow) = status;
    }

    /// [`Self::record`] for the end of a change that began in `session`: dropped when this PC
    /// forgot the account meanwhile, so one account's "Stored" never reaches the next sign-in.
    fn record_in(&self, session: u64, status: EscrowStatus) {
        let now = lock(&self.session);
        if *now == session {
            self.record(status);
        }
    }

    /// Switch the account to `mode` by making a new recovery code, see [`ModeChange`].
    ///
    /// Strict deletes the escrow row first, so a failed delete changes nothing, then rotates; the
    /// new code is never uploaded. If the rotation then fails the account is Strict with its old
    /// code still live: that is [`ModeError::RotationPending`], and calling `set_mode(Strict)`
    /// again finishes it (the delete is repeatable).
    ///
    /// Easy first ends the account's other sessions (a device removed while Strict still holds
    /// one, and could otherwise read the new code), then rotates, then stores the new code. A
    /// session that cannot be ended stops the switch before anything changes. The code in use
    /// cannot be read back on a Ready device, so Easy cannot just upload "the current code".
    pub fn set_mode(&self, account: &Account, mode: EscrowMode) -> Result<ModeChange, ModeError> {
        self.set_mode_in(self.current_session(), account, mode)
    }

    /// [`Self::set_mode`] for a caller that read the session already: the outcome is recorded
    /// only while `session` is still the current one.
    fn set_mode_in(
        &self,
        session: u64,
        account: &Account,
        mode: EscrowMode,
    ) -> Result<ModeChange, ModeError> {
        let escrow = self
            .escrow
            .as_ref()
            .ok_or(ModeError::Failed(SyncError::Unavailable))?;
        let (svc, _) = self.service().map_err(ModeError::Failed)?;
        self.record(EscrowStatus::NotUsed);
        if mode == EscrowMode::Easy {
            // Easy puts the code on the server: from here this device no longer vouches for
            // Strict, even if the switch fails half way.
            sync_mode::clear_strict(&*self.store);
        }
        let (code, status) = match mode {
            EscrowMode::Strict => {
                escrow
                    .remove()
                    .map_err(|e| ModeError::Failed(key_error(e.into())))?;
                let code = svc
                    .regenerate_recovery(self.kdf)
                    .map_err(|e| ModeError::RotationPending(key_error(e)))?;
                (code, EscrowStatus::NotUsed)
            }
            EscrowMode::Easy => {
                let prep = escrow.prepare_rotation(&*self.dir, Rotation::ToEasy);
                if !matches!(prep, Prep::Create(_)) {
                    return Err(ModeError::Failed(SyncError::Network));
                }
                let code = svc
                    .regenerate_recovery(self.kdf)
                    .map_err(|e| ModeError::Failed(key_error(e)))?;
                let status = escrow.finish_rotation(prep, &code);
                (code, status)
            }
        };
        self.record_in(session, status);
        if mode == EscrowMode::Strict {
            self.confirm_strict(session, account);
        }
        tracing::info!("sync escrow mode set to {mode:?}");
        Ok(ModeChange {
            code: recovery_text(&code),
            escrowed: status == EscrowStatus::Stored,
        })
    }

    /// Run a rotation of the recovery code and keep the escrow in step with it. Before: for an
    /// account that is Easy (its row holds the live code) a [`Rotation::Remove`] first ends the
    /// other sessions. After: the new code replaces the row, with the generation the rotation
    /// will have used (`live id + 1`; another device rotating in the same instant leaves a row
    /// whose generation is wrong, which the unlock guard treats as stale and pairs instead).
    /// A bad or untrusted row is deleted and never replaced. The outcome is kept for
    /// [`Self::escrow_status`].
    fn rotated(
        &self,
        session: u64,
        rotation: Rotation,
        rotate: impl FnOnce() -> Result<RecoveryCode, KeyError>,
    ) -> Result<KeyDone, SyncError> {
        self.record(EscrowStatus::NotUsed);
        let prep = match &self.escrow {
            Some(escrow) => escrow.prepare_rotation(&*self.dir, rotation),
            None => Prep::Skip,
        };
        let code = rotate().map_err(key_error)?;
        if let Some(escrow) = &self.escrow {
            self.record_in(session, escrow.finish_rotation(prep, &code));
        }
        Ok(KeyDone::NewRecovery(recovery_text(&code)))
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

/// Why [`DirectoryKeys::set_mode`] did not finish.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModeError {
    /// Nothing changed: the account is as it was.
    Failed(SyncError),
    /// Switch to Strict: the escrow row is deleted but the new recovery code was not made, so
    /// the account is Strict with its old code still live. Call `set_mode(Strict)` again.
    RotationPending(SyncError),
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

/// Unlocks this device with a recovery code the user typed.
fn recover_typed(svc: &KeyService<'_>, text: &SecretString) -> Result<KeyDone, SyncError> {
    let code = RecoveryCode::parse(text.expose_secret()).map_err(|_| SyncError::BadRecoveryCode)?;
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
    /// Without a pick, a new account is Strict: nothing is published unless Easy is asked for.
    fn prepare(&self, account: &Account) -> Result<KeyOutcome, SyncError> {
        self.prepare_first(account, EscrowMode::Strict)
    }

    fn prepare_first(&self, account: &Account, first: EscrowMode) -> Result<KeyOutcome, SyncError> {
        let session = self.current_session();
        let (svc, _) = self.service()?;
        match svc.state().map_err(key_error)? {
            KeyState::Ready => Ok(KeyOutcome::Ready),
            KeyState::NeedsSetup => {
                let code = svc.first_setup(self.kdf).map_err(key_error)?;
                tracing::info!("sync account created, this device holds the keys");
                // A new account starts in the mode the user picked. Never done for an account
                // that already exists. Strict, or no escrow in this build: nothing is published.
                let escrow = self.escrow.as_ref().filter(|_| first == EscrowMode::Easy);
                if escrow.is_none() {
                    self.confirm_strict(session, account);
                }
                self.record_in(
                    session,
                    match escrow {
                        Some(escrow) if escrow.publish(&*self.dir, &code) => EscrowStatus::Stored,
                        Some(_) => EscrowStatus::NotStored,
                        None => EscrowStatus::NotUsed,
                    },
                );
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

    fn devices_seen(&self, account: &Account) -> Option<Vec<String>> {
        devices::load(&*self.store, account)
    }

    fn save_devices_seen(&self, account: &Account, ids: &[String]) {
        devices::save(&*self.store, account, ids);
    }

    fn act(&self, account: &Account, action: &KeyAction) -> Result<KeyDone, SyncError> {
        // Read once, before anything runs: a session ended while the action runs must not get
        // its outcome, even if a later step would read the session again.
        let session = self.current_session();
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
            KeyAction::Remove(id) => self.rotated(session, Rotation::Remove, || {
                svc.remove_device(&DeviceId(id.clone()), self.kdf)
            }),
            KeyAction::ConfirmPairing => svc
                .confirm_pairing()
                .map(|()| KeyDone::PairingConfirmed)
                .map_err(key_error),
            KeyAction::RegenerateRecovery => self.rotated(session, Rotation::Regenerate, || {
                svc.regenerate_recovery(self.kdf)
            }),
            KeyAction::SetMode(mode) => match self.set_mode_in(session, account, *mode) {
                Ok(change) => Ok(KeyDone::ModeSet {
                    mode: *mode,
                    code: change.code,
                    escrowed: change.escrowed,
                }),
                Err(ModeError::Failed(e)) => Err(e),
                Err(ModeError::RotationPending(e)) => Ok(KeyDone::ModeHalfDone(e)),
            },
            KeyAction::Recover(text) => recover_typed(&svc, text),
        }
    }

    fn forget_local(&self) {
        if let Ok((svc, _)) = self.service() {
            svc.forget_local();
        }
        self.end_session();
    }

    fn mode(&self) -> Result<EscrowMode, SyncError> {
        DirectoryKeys::mode(self)
    }

    fn escrow_status(&self) -> EscrowStatus {
        DirectoryKeys::escrow_status(self)
    }

    fn forget_all_local(&self) {
        // Not through `service()`: that would make a device id just to delete it.
        self.end_session();
        for name in [
            DEVICE_ID_NAME,
            keys::KEYRING_NAME,
            keys::DEVICE_SECRET_NAME,
            keys::ACCOUNT_PIN_NAME,
            keys::PAIR_NONCE_NAME,
            keys::PAIR_APPROVER_NAME,
            keys::PAIR_CONFIRMED_NAME,
            sync_mode::STRICT_CONFIRMED_NAME,
            devices::DEVICES_SEEN_NAME,
        ] {
            self.store.delete(name);
        }
    }
}

#[cfg(test)]
mod tests;
