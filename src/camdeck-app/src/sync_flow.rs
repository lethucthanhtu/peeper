//! Sign-in and sync flow (ADR-0061): the state machine behind "sign in once and everything comes
//! down", and the seams the real service plugs into later.
//!
//! This module has no crypto and no network. [`SyncService`] is the seam for the account and the
//! sync itself; [`SyncKeys`] is the seam for the end-to-end keys (ADR-0051, decision A: automatic
//! keys, new devices approved from a signed-in one, a one-time recovery code). A build without a
//! sync backend ships [`DisabledSyncService`] and [`NoKeys`], which never leave the PC; a build
//! with one wires `cloud::SupabaseSync` (Google sign-in). Tests use `FakeSyncService` (test builds
//! only).

#[cfg(test)]
use std::sync::Mutex;

use camdeck_core::secret::SecretString;
#[cfg(test)]
use camdeck_core::sync::lock;
use secrecy::ExposeSecret as _;

use crate::sync_escrow::{EscrowMode, EscrowStatus};

mod mode;
pub use mode::{ModeRead, ModeState, ModeView, skip_saved_step};

/// The signed-in account. Only what the UI shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    pub email: String,
}

/// What a first sign-in is about to bring down, counted per kind.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Preview {
    pub cameras: usize,
    pub accounts: usize,
    pub preferences: usize,
}

/// What one finished sync round came to, in counts only (ADR-0063).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SyncReport {
    /// Remote versions taken in.
    pub pulled: usize,
    /// Rows the server stored.
    pub pushed: usize,
    /// Local edits replaced by a newer edit from another device before they were pushed.
    pub conflicts: usize,
    /// Records this device cannot open (a newer app, or a key it does not have).
    pub unreadable: usize,
    /// Items too large to sync.
    pub too_large: usize,
    /// When the round finished, in Unix seconds; 0 when unknown.
    pub at: i64,
}

/// Why a sign-in or a sync failed. The UI maps each to a sentence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncError {
    /// This build has no sync service.
    Unavailable,
    /// The service refused the sign-in, or the session ended: sign in again.
    BadCredentials,
    /// The sign-in was cancelled, or not finished in the browser in time.
    Cancelled,
    /// The service could not be reached.
    Network,
    /// The synced data could not be unlocked on this PC.
    Key,
    /// The recovery code is not the one this account was set up with.
    BadRecoveryCode,
    /// This is the last device on the account; removing it would lock the data out for good.
    LastDevice,
    /// The account's sync storage is full.
    StorageFull,
    /// The service refused the data this PC sent.
    Refused,
    /// This PC's clock is far off, or the saved sync clock is damaged.
    Clock,
    /// The sync state could not be saved on this PC.
    Disk,
}

/// The account and sync service. Calls block, so the app runs them off the UI thread.
pub trait SyncService: Send + Sync {
    /// Whether this build can sign in at all.
    fn available(&self) -> bool;
    /// The account a previous run left signed in, if any.
    fn session(&self) -> Option<Account>;
    /// Signs in through the browser (Google) and waits until the user finishes there, cancels
    /// ([`cancel_sign_in`](Self::cancel_sign_in)) or the wait times out.
    fn sign_in(&self) -> Result<Account, SyncError>;
    /// Stops a running [`sign_in`](Self::sign_in); it then returns [`SyncError::Cancelled`].
    fn cancel_sign_in(&self) {}
    /// Ends the session on the server and forgets it on this PC.
    fn sign_out(&self);
    /// What a first sync of `account` would bring down.
    fn preview(&self, account: &Account) -> Result<Preview, SyncError>;
    /// Checks that `account` still answers before a record round (the session is live and the
    /// key directory is reachable). The records themselves move through
    /// [`crate::record_sync::runner::RecordSync`].
    fn check(&self, account: &Account) -> Result<(), SyncError>;
}

/// A one-time recovery code, kept only until the user confirms they saved it. Its `Debug` never
/// prints the code.
#[derive(Clone)]
pub struct RecoveryText(SecretString);

impl RecoveryText {
    pub fn new(code: String) -> RecoveryText {
        RecoveryText(SecretString::from(code))
    }
    /// The code, for the one card that shows it.
    pub fn reveal(&self) -> &str {
        self.0.expose_secret()
    }
}

impl std::fmt::Debug for RecoveryText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RecoveryText(<redacted>)")
    }
}

impl PartialEq for RecoveryText {
    fn eq(&self, other: &Self) -> bool {
        self.reveal() == other.reveal()
    }
}

impl Eq for RecoveryText {}

/// What preparing the keys on this PC came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyOutcome {
    /// The account key is on this PC; syncing can go on.
    Ready,
    /// First device on the account: keys were made, and this recovery code must be shown once.
    NewRecovery(RecoveryText),
    /// First device on the account, and the server keeps the recovery code (Easy mode, ADR-0077):
    /// keys were made and there is no code for the user to save. Made from `NewRecovery` by
    /// [`mode::skip_saved_step`].
    Escrowed,
    /// Another device holds the account key: approve this PC there, matching `code`. The code
    /// is `None` until the other device has answered the request (ADR-0051, pairing).
    /// `confirmed` once the user said here that the other device shows the same code: only then
    /// does this PC take a key from that device.
    AwaitingApproval {
        code: Option<String>,
        confirmed: bool,
    },
}

/// One device on the account, for the device list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceRow {
    pub id: String,
    pub name: String,
    /// This PC.
    pub this_device: bool,
}

/// A new device waiting to be approved from this one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingRow {
    pub id: String,
    pub name: String,
    /// The code the new device shows; the user checks it matches before approving. `None` until
    /// the new device has shown it: approving needs the code.
    pub code: Option<String>,
}

/// The devices on the account, as the Settings page lists them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeyView {
    pub devices: Vec<DeviceRow>,
    pub pending: Vec<PendingRow>,
}

/// Something the user does to the account keys.
#[derive(Clone, Debug)]
pub enum KeyAction {
    Approve(String),
    Deny(String),
    Remove(String),
    RegenerateRecovery,
    /// Unlock this PC with the recovery code, when no other device is left to approve it.
    Recover(SecretString),
    /// While waiting for approval: the other device shows the same code as this PC.
    ConfirmPairing,
    /// Switches the account to Easy or Strict. Makes a new recovery code.
    SetMode(EscrowMode),
}

/// What a finished [`KeyAction`] did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyDone {
    Approved,
    Denied,
    /// The recovery code unlocked this PC.
    Recovered,
    /// A new recovery code; the old one no longer works. Removing a device also makes one, so
    /// the removed device cannot use the old code's key (ADR-0051).
    NewRecovery(RecoveryText),
    /// This PC now trusts the device that showed the same code.
    PairingConfirmed,
    /// The account is now in `mode`. `code` is the new recovery code; `escrowed` says whether the
    /// server holds it (always false for Strict).
    ModeSet {
        mode: EscrowMode,
        code: RecoveryText,
        escrowed: bool,
    },
    /// The switch to Strict is half done: the server no longer keeps the code, but the new one was
    /// not made. Trying again finishes it.
    ModeHalfDone(SyncError),
}

/// The device list changed since the last time this PC fetched it: a device was removed (and the
/// key rotated) or added. Shown until the user has seen it, so a change nobody here made stands
/// out (ADR-0051, residual fork risk).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeviceNotice {
    pub removed: Vec<String>,
    pub added: Vec<String>,
}

impl DeviceNotice {
    /// What changed from `before` to `after`, by device id; `None` when nothing did.
    pub fn between(before: &KeyView, after: &KeyView) -> Option<DeviceNotice> {
        let has = |v: &KeyView, id: &str| v.devices.iter().any(|d| d.id == id);
        let removed: Vec<String> = before
            .devices
            .iter()
            .filter(|d| !has(after, &d.id))
            .map(|d| d.name.clone())
            .collect();
        let added: Vec<String> = after
            .devices
            .iter()
            .filter(|d| !has(before, &d.id))
            .map(|d| d.name.clone())
            .collect();
        (!removed.is_empty() || !added.is_empty()).then_some(DeviceNotice { removed, added })
    }

    fn merge(self, newer: DeviceNotice) -> DeviceNotice {
        let mut out = self;
        for name in newer.removed {
            if let Some(i) = out.added.iter().position(|n| *n == name) {
                out.added.remove(i);
            } else {
                out.removed.push(name);
            }
        }
        out.added.extend(newer.added);
        out
    }
}

/// The account keys (ADR-0051, decision A). Calls block, so the app runs them off the UI thread.
/// No secret ever comes back except a fresh recovery code, which is shown once.
pub trait SyncKeys: Send + Sync {
    /// Makes the account key usable here: loads it, creates it on the first device, or asks to
    /// be approved from another device. Runs by itself after sign-in and at start-up.
    fn prepare(&self, account: &Account) -> Result<KeyOutcome, SyncError>;
    /// The devices on the account and the approvals waiting for this one.
    fn view(&self, account: &Account) -> Result<KeyView, SyncError>;
    fn act(&self, account: &Account, action: &KeyAction) -> Result<KeyDone, SyncError>;
    /// Forgets this PC's copy of the keys (sign-out). The account itself is untouched.
    fn forget_local(&self);
    /// The account's recovery mode, read from the server. One call costs server reads and a key
    /// derivation: the flow calls it once and keeps the answer (see [`ModeState`]).
    fn mode(&self) -> Result<EscrowMode, SyncError>;
    /// Whether the server holds the account's recovery code, as the last change left it. Free:
    /// answers from memory.
    fn escrow_status(&self) -> EscrowStatus;
    /// Deletes everything this PC keeps for sync: the keyring, the device secret, the account
    /// pin, the pairing state and the device id ("Also forget sync data on this device"). No
    /// network call, and nothing is created on the way.
    fn forget_all_local(&self);
}

/// The production keys: off, like [`DisabledSyncService`].
#[derive(Clone, Copy, Debug, Default)]
pub struct NoKeys;

impl SyncKeys for NoKeys {
    fn prepare(&self, _: &Account) -> Result<KeyOutcome, SyncError> {
        Err(SyncError::Unavailable)
    }
    fn view(&self, _: &Account) -> Result<KeyView, SyncError> {
        Err(SyncError::Unavailable)
    }
    fn act(&self, _: &Account, _: &KeyAction) -> Result<KeyDone, SyncError> {
        Err(SyncError::Unavailable)
    }
    fn forget_local(&self) {}
    fn mode(&self) -> Result<EscrowMode, SyncError> {
        Err(SyncError::Unavailable)
    }
    fn escrow_status(&self) -> EscrowStatus {
        EscrowStatus::NotUsed
    }
    fn forget_all_local(&self) {}
}

/// The production service: off. It never reaches the network.
#[derive(Clone, Copy, Debug, Default)]
pub struct DisabledSyncService;

impl SyncService for DisabledSyncService {
    fn available(&self) -> bool {
        false
    }
    fn session(&self) -> Option<Account> {
        None
    }
    fn sign_in(&self) -> Result<Account, SyncError> {
        Err(SyncError::Unavailable)
    }
    fn sign_out(&self) {}
    fn preview(&self, _: &Account) -> Result<Preview, SyncError> {
        Err(SyncError::Unavailable)
    }
    fn check(&self, _: &Account) -> Result<(), SyncError> {
        Err(SyncError::Unavailable)
    }
}

/// An in-memory service for tests: one account, scripted answers, a log of calls. Test-only, so
/// a release build cannot be wired to it by mistake.
#[cfg(test)]
pub struct FakeSyncService {
    email: String,
    pub preview_data: Preview,
    inner: Mutex<FakeInner>,
}

#[cfg(test)]
#[derive(Default)]
struct FakeInner {
    session: Option<Account>,
    /// The error the next sign-in fails with.
    sign_in_error: Option<SyncError>,
    /// Errors the next syncs fail with, oldest first.
    sync_errors: Vec<SyncError>,
    calls: Vec<&'static str>,
}

#[cfg(test)]
impl FakeSyncService {
    /// A service whose browser sign-in comes back as `email`.
    pub fn new(email: &str) -> FakeSyncService {
        FakeSyncService {
            email: email.to_owned(),
            preview_data: Preview {
                cameras: 2,
                accounts: 1,
                preferences: 6,
            },
            inner: Mutex::new(FakeInner::default()),
        }
    }

    /// Starts signed in, as if the previous run had left a session.
    pub fn with_session(self) -> FakeSyncService {
        lock(&self.inner).session = Some(Account {
            email: self.email.clone(),
        });
        self
    }

    /// The next sign-in fails with `e`, as when the user cancels in the browser.
    pub fn fail_next_sign_in(&self, e: SyncError) {
        lock(&self.inner).sign_in_error = Some(e);
    }

    /// The next sync fails with `e`.
    pub fn fail_next_sync(&self, e: SyncError) {
        lock(&self.inner).sync_errors.push(e);
    }

    /// The calls made so far, in order.
    pub fn calls(&self) -> Vec<&'static str> {
        lock(&self.inner).calls.clone()
    }
}

#[cfg(test)]
impl SyncService for FakeSyncService {
    fn available(&self) -> bool {
        true
    }
    fn session(&self) -> Option<Account> {
        let mut i = lock(&self.inner);
        i.calls.push("session");
        i.session.clone()
    }
    fn sign_in(&self) -> Result<Account, SyncError> {
        let mut i = lock(&self.inner);
        i.calls.push("sign_in");
        if let Some(e) = i.sign_in_error.take() {
            return Err(e);
        }
        let account = Account {
            email: self.email.clone(),
        };
        i.session = Some(account.clone());
        Ok(account)
    }
    fn sign_out(&self) {
        let mut i = lock(&self.inner);
        i.calls.push("sign_out");
        i.session = None;
    }
    fn preview(&self, _: &Account) -> Result<Preview, SyncError> {
        lock(&self.inner).calls.push("preview");
        Ok(self.preview_data)
    }
    fn check(&self, _: &Account) -> Result<(), SyncError> {
        let mut i = lock(&self.inner);
        i.calls.push("check");
        if i.sync_errors.is_empty() {
            Ok(())
        } else {
            Err(i.sync_errors.remove(0))
        }
    }
}

/// The whole sign-in step the runtime runs off the UI thread: sign in, then preview. The keys
/// come next, as their own step ([`SyncKeys::prepare`]).
pub fn run_sign_in(service: &dyn SyncService) -> Result<(Account, Preview), SyncError> {
    let account = service.sign_in()?;
    let preview = service.preview(&account)?;
    Ok((account, preview))
}

/// Where the flow is, for the Settings page and the status indicator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncStatus {
    SignedOut,
    SigningIn,
    Syncing,
    UpToDate(SyncReport),
    /// Signed in, but the keys need the user: save the recovery code, or approve this PC from
    /// another device.
    NeedsKey,
    /// A sign-in or a sync failed.
    Failed(SyncError),
}

/// Where the account keys are on this PC.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum KeyPhase {
    /// Not prepared yet this run.
    #[default]
    Unknown,
    Ready,
    /// A new recovery code, shown once until the user confirms they saved it. `replaced` is
    /// true when it replaces an older code (device removal or a new code), which then no longer
    /// works.
    ShowRecovery {
        code: RecoveryText,
        replaced: bool,
    },
    /// Waiting for another device to approve this one.
    AwaitingApproval {
        code: Option<String>,
        /// The user confirmed here that the codes match.
        confirmed: bool,
    },
}

/// How the indicator reads at a glance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Good,
    Warn,
    Bad,
    Idle,
}

/// The sign-in and sync state of the app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncFlow {
    /// This build can sign in. False until the app has asked the service.
    pub available: bool,
    pub status: SyncStatus,
    pub account: Option<Account>,
    /// What the first sign-in brought down, shown until sign-out.
    pub preview: Option<Preview>,
    pub keys: KeyPhase,
    /// The devices on the account, once fetched.
    pub key_view: Option<KeyView>,
    /// A key action (approve, remove, regenerate, recover) is running.
    pub key_busy: bool,
    /// Why the last key action failed, shown next to the device list.
    pub key_error: Option<SyncError>,
    /// The device list changed since this PC last saw it.
    pub device_notice: Option<DeviceNotice>,
    /// The account's recovery mode, read once and kept.
    pub mode: ModeState,
}

impl Default for SyncFlow {
    fn default() -> Self {
        SyncFlow {
            available: false,
            status: SyncStatus::SignedOut,
            account: None,
            preview: None,
            keys: KeyPhase::Unknown,
            key_view: None,
            key_busy: false,
            key_error: None,
            device_notice: None,
            mode: ModeState::default(),
        }
    }
}

impl SyncFlow {
    /// A sign-in or a sync is running.
    pub fn busy(&self) -> bool {
        matches!(self.status, SyncStatus::SigningIn | SyncStatus::Syncing)
    }

    /// The service answered the start-up question. Returns the account to sync at once.
    pub fn restored(&mut self, available: bool, account: Option<Account>) -> Option<Account> {
        self.available = available;
        let account = account.filter(|_| available)?;
        self.account = Some(account.clone());
        self.status = SyncStatus::Syncing;
        Some(account)
    }

    /// The user asked to sign in. False when that cannot start now.
    pub fn begin_sign_in(&mut self) -> bool {
        if !self.available || self.busy() || self.account.is_some() {
            return false;
        }
        self.status = SyncStatus::SigningIn;
        true
    }

    /// Sign-in finished. Returns the account to sync at once.
    pub fn signed_in(&mut self, result: Result<(Account, Preview), SyncError>) -> Option<Account> {
        if self.status != SyncStatus::SigningIn {
            return None;
        }
        match result {
            Ok((account, preview)) => {
                self.account = Some(account.clone());
                self.preview = Some(preview);
                self.status = SyncStatus::Syncing;
                Some(account)
            }
            Err(e) => {
                self.status = SyncStatus::Failed(e);
                None
            }
        }
    }

    /// The account key is not usable yet, so the next step for an account returned by
    /// [`restored`](Self::restored), [`signed_in`](Self::signed_in) or
    /// [`begin_sync`](Self::begin_sync) is [`SyncKeys::prepare`], not the sync.
    pub fn needs_keys(&self) -> bool {
        self.keys != KeyPhase::Ready
    }

    /// "Sync now" or "Try again". Returns the account to sync. Not while the keys wait for the
    /// user; that card has its own buttons.
    pub fn begin_sync(&mut self) -> Option<Account> {
        if self.busy() || self.status == SyncStatus::NeedsKey {
            return None;
        }
        let account = self.account.clone()?;
        self.status = SyncStatus::Syncing;
        Some(account)
    }

    /// A sync finished. A result that arrives after sign-out is dropped.
    pub fn finished(&mut self, result: Result<SyncReport, SyncError>) {
        if self.account.is_none() || self.status != SyncStatus::Syncing {
            return;
        }
        self.status = match result {
            Ok(report) => SyncStatus::UpToDate(report),
            Err(e) => SyncStatus::Failed(e),
        };
    }

    /// The key step finished. Returns the account to sync when the keys are ready.
    pub fn keys_ready(&mut self, result: Result<KeyOutcome, SyncError>) -> Option<Account> {
        if self.account.is_none() || self.status != SyncStatus::Syncing {
            return None;
        }
        match result {
            Ok(KeyOutcome::Ready) => {
                self.keys = KeyPhase::Ready;
                self.account.clone()
            }
            Ok(KeyOutcome::NewRecovery(code)) => {
                self.keys = KeyPhase::ShowRecovery {
                    code,
                    replaced: false,
                };
                self.status = SyncStatus::NeedsKey;
                None
            }
            Ok(KeyOutcome::Escrowed) => {
                // Easy: the server holds the code, so there is nothing to save. We just made
                // the account that way, so the mode is known without a read.
                self.keys = KeyPhase::Ready;
                self.mode = ModeState::known(EscrowMode::Easy, EscrowStatus::Stored);
                self.account.clone()
            }
            Ok(KeyOutcome::AwaitingApproval { code, confirmed }) => {
                self.keys = KeyPhase::AwaitingApproval { code, confirmed };
                self.status = SyncStatus::NeedsKey;
                None
            }
            Err(e) => {
                self.status = SyncStatus::Failed(e);
                None
            }
        }
    }

    /// "I saved it": the recovery code is hidden for good. Returns the account to sync when the
    /// first sync was waiting on it.
    pub fn recovery_saved(&mut self) -> Option<Account> {
        if !matches!(self.keys, KeyPhase::ShowRecovery { .. }) {
            return None;
        }
        self.keys = KeyPhase::Ready;
        if self.status != SyncStatus::NeedsKey {
            return None;
        }
        self.status = SyncStatus::Syncing;
        self.account.clone()
    }

    /// "Check again" while waiting for approval. Returns the account whose keys to prepare.
    pub fn check_approval(&mut self) -> Option<Account> {
        if self.status != SyncStatus::NeedsKey
            || !matches!(self.keys, KeyPhase::AwaitingApproval { .. })
        {
            return None;
        }
        self.status = SyncStatus::Syncing;
        self.account.clone()
    }

    /// The device list arrived. A list that arrives after sign-out is dropped.
    pub fn key_view_ready(&mut self, result: Result<KeyView, SyncError>) {
        if self.account.is_none() {
            return;
        }
        match result {
            Ok(view) => {
                // The first list after sign-in is the baseline; later ones are compared to it.
                let change = self
                    .key_view
                    .as_ref()
                    .and_then(|before| DeviceNotice::between(before, &view));
                if let Some(change) = change {
                    self.device_notice = Some(match self.device_notice.take() {
                        Some(old) => old.merge(change),
                        None => change,
                    })
                    .filter(|n| !n.removed.is_empty() || !n.added.is_empty());
                }
                self.key_view = Some(view);
            }
            Err(e) => self.key_error = Some(e),
        }
    }

    /// The user has read the device-change notice.
    pub fn device_notice_seen(&mut self) {
        self.device_notice = None;
    }

    /// The user started a key action. False when one is already running or nobody is signed in.
    pub fn begin_key_action(&mut self) -> bool {
        if self.key_busy || self.account.is_none() {
            return false;
        }
        self.key_busy = true;
        self.key_error = None;
        true
    }

    /// A key action finished. Returns the account to sync when a recovery code unlocked this PC.
    pub fn key_done(&mut self, result: Result<KeyDone, SyncError>) -> Option<Account> {
        if !self.key_busy || self.account.is_none() {
            return None;
        }
        self.key_busy = false;
        let result = self.settle_mode(result)?;
        match result {
            Ok(KeyDone::Recovered) => {
                self.keys = KeyPhase::Ready;
                self.status = SyncStatus::Syncing;
                self.account.clone()
            }
            Ok(KeyDone::NewRecovery(code)) => {
                self.keys = KeyPhase::ShowRecovery {
                    code,
                    replaced: true,
                };
                None
            }
            Ok(KeyDone::PairingConfirmed) => {
                if let KeyPhase::AwaitingApproval { confirmed, .. } = &mut self.keys {
                    *confirmed = true;
                }
                None
            }
            Ok(KeyDone::Approved | KeyDone::Denied) => None,
            // `settle_mode` took these.
            Ok(KeyDone::ModeSet { .. } | KeyDone::ModeHalfDone(_)) => None,
            Err(e) => {
                self.key_error = Some(e);
                None
            }
        }
    }

    pub fn sign_out(&mut self) {
        self.account = None;
        self.preview = None;
        self.status = SyncStatus::SignedOut;
        self.keys = KeyPhase::Unknown;
        self.key_view = None;
        self.key_busy = false;
        self.key_error = None;
        self.device_notice = None;
        self.mode = ModeState::default();
    }

    /// The tone and key of the one-line status, for the Settings chip and for a title-bar
    /// indicator (the shell hooks into this; see ADR-0061).
    pub fn indicator(&self) -> (Tone, SyncStatusText) {
        if !self.available {
            return (Tone::Idle, SyncStatusText::Unavailable);
        }
        match self.status {
            SyncStatus::SignedOut => (Tone::Idle, SyncStatusText::SignedOut),
            SyncStatus::SigningIn => (Tone::Warn, SyncStatusText::SigningIn),
            SyncStatus::Syncing => (Tone::Warn, SyncStatusText::Syncing),
            SyncStatus::UpToDate(_) => (Tone::Good, SyncStatusText::UpToDate),
            SyncStatus::NeedsKey => (Tone::Warn, SyncStatusText::NeedsKey),
            // Offline is a pause, not a fault: the app tries again by itself.
            SyncStatus::Failed(SyncError::Network) => (Tone::Warn, SyncStatusText::Offline),
            SyncStatus::Failed(_) => (Tone::Bad, SyncStatusText::Failed),
        }
    }
}

/// Which words the status line uses; the UI maps each to a translated string.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncStatusText {
    Unavailable,
    SignedOut,
    SigningIn,
    Syncing,
    UpToDate,
    /// The service could not be reached; the app tries again by itself.
    Offline,
    NeedsKey,
    Failed,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ready() -> SyncFlow {
        SyncFlow {
            available: true,
            ..SyncFlow::default()
        }
    }

    #[test]
    fn the_disabled_service_never_signs_in() {
        let s = DisabledSyncService;
        assert!(!s.available());
        assert!(s.session().is_none());
        assert_eq!(s.sign_in(), Err(SyncError::Unavailable));
    }

    #[test]
    fn a_sign_in_signs_in_and_previews() {
        let svc = FakeSyncService::new("a@b.c");
        let (account, preview) = run_sign_in(&svc).unwrap();
        assert_eq!(account.email, "a@b.c");
        assert_eq!(preview, svc.preview_data);
        assert_eq!(svc.calls(), ["sign_in", "preview"]);
    }

    #[test]
    fn a_cancelled_sign_in_stops_before_the_preview() {
        let svc = FakeSyncService::new("a@b.c");
        svc.fail_next_sign_in(SyncError::Cancelled);
        let r = run_sign_in(&svc);
        assert_eq!(r, Err(SyncError::Cancelled));
        assert_eq!(svc.calls(), ["sign_in"]);
    }

    #[test]
    fn the_flow_starts_signed_out_and_unavailable() {
        let f = SyncFlow::default();
        assert_eq!(f.status, SyncStatus::SignedOut);
        assert_eq!(f.indicator(), (Tone::Idle, SyncStatusText::Unavailable));
        assert!(!f.busy());
    }

    #[test]
    fn it_cannot_sign_in_while_unavailable_or_busy() {
        let mut f = SyncFlow::default();
        assert!(!f.begin_sign_in());
        let mut f = ready();
        assert!(f.begin_sign_in());
        assert!(!f.begin_sign_in(), "a second click while signing in");
    }

    #[test]
    fn a_sign_in_goes_on_to_sync_by_itself_and_keeps_the_preview() {
        let mut f = ready();
        f.begin_sign_in();
        let account = Account {
            email: "a@b.c".into(),
        };
        let preview = Preview {
            cameras: 2,
            accounts: 1,
            preferences: 6,
        };
        let next = f.signed_in(Ok((account.clone(), preview)));
        assert_eq!(next, Some(account));
        assert_eq!(f.status, SyncStatus::Syncing);
        assert_eq!(f.preview, Some(preview));
        let report = SyncReport {
            pulled: 9,
            ..SyncReport::default()
        };
        f.finished(Ok(report));
        assert_eq!(f.status, SyncStatus::UpToDate(report));
        assert_eq!(f.indicator(), (Tone::Good, SyncStatusText::UpToDate));
        assert!(f.begin_sync().is_some(), "Sync now still works");
    }

    #[test]
    fn a_failed_sign_in_keeps_no_account_and_has_no_retry() {
        let mut f = ready();
        f.begin_sign_in();
        assert_eq!(f.signed_in(Err(SyncError::BadCredentials)), None);
        assert_eq!(f.status, SyncStatus::Failed(SyncError::BadCredentials));
        assert_eq!(f.account, None);
        assert_eq!(f.begin_sync(), None, "nothing to retry without an account");
        assert!(f.begin_sign_in(), "the button takes a new try");
    }

    #[test]
    fn a_failed_sync_can_be_retried() {
        let mut f = ready();
        let account = Account {
            email: "a@b.c".into(),
        };
        f.restored(true, Some(account.clone()));
        f.finished(Err(SyncError::Network));
        assert_eq!(f.status, SyncStatus::Failed(SyncError::Network));
        assert_eq!(f.indicator(), (Tone::Warn, SyncStatusText::Offline));
        assert_eq!(f.begin_sync(), Some(account));
        assert_eq!(f.status, SyncStatus::Syncing);
        assert_eq!(f.begin_sync(), None, "already syncing");
    }

    #[test]
    fn start_up_syncs_a_left_over_session_and_ignores_it_when_unavailable() {
        let account = Account {
            email: "a@b.c".into(),
        };
        let mut f = SyncFlow::default();
        assert_eq!(
            f.restored(true, Some(account.clone())),
            Some(account.clone())
        );
        assert_eq!(f.status, SyncStatus::Syncing);
        let mut f = SyncFlow::default();
        assert_eq!(f.restored(false, Some(account)), None);
        assert_eq!(f.account, None);
        let mut f = SyncFlow::default();
        assert_eq!(f.restored(true, None), None);
        assert_eq!(f.status, SyncStatus::SignedOut);
        assert!(f.available);
    }

    #[test]
    fn a_result_that_arrives_after_sign_out_is_dropped() {
        let mut f = ready();
        f.restored(
            true,
            Some(Account {
                email: "a@b.c".into(),
            }),
        );
        f.sign_out();
        f.finished(Ok(SyncReport::default()));
        assert_eq!(f.status, SyncStatus::SignedOut);
        assert_eq!(f.preview, None);
    }

    #[test]
    fn the_fake_replays_scripted_sync_errors_then_succeeds() {
        let svc = FakeSyncService::new("a@b.c");
        let account = Account {
            email: "a@b.c".into(),
        };
        svc.fail_next_sync(SyncError::Network);
        assert_eq!(svc.check(&account), Err(SyncError::Network));
        assert_eq!(svc.check(&account), Ok(()));
    }

    fn account() -> Account {
        Account {
            email: "a@b.c".into(),
        }
    }

    /// Signed in and waiting on the key step, as right after a sign-in or a start-up.
    fn preparing() -> SyncFlow {
        let mut f = SyncFlow::default();
        f.restored(true, Some(account()));
        f
    }

    #[test]
    fn the_production_keys_are_off() {
        assert_eq!(NoKeys.prepare(&account()), Err(SyncError::Unavailable));
        assert_eq!(NoKeys.view(&account()), Err(SyncError::Unavailable));
        assert_eq!(
            NoKeys.act(&account(), &KeyAction::RegenerateRecovery),
            Err(SyncError::Unavailable)
        );
    }

    #[test]
    fn a_recovery_code_never_shows_in_debug_output() {
        let code = RecoveryText::new("ABCD-EFGH-JKMN-PQRS-TVWX-YZ23".into());
        let shown = format!(
            "{code:?} {:?}",
            KeyPhase::ShowRecovery {
                code: code.clone(),
                replaced: true
            }
        );
        assert!(!shown.contains("ABCD"), "{shown}");
        assert_eq!(code.reveal(), "ABCD-EFGH-JKMN-PQRS-TVWX-YZ23");
    }

    #[test]
    fn the_keys_come_before_the_first_sync() {
        let mut f = preparing();
        assert!(f.needs_keys());
        assert_eq!(f.keys_ready(Ok(KeyOutcome::Ready)), Some(account()));
        assert!(!f.needs_keys());
        assert_eq!(f.status, SyncStatus::Syncing, "the sync runs next");
    }

    #[test]
    fn a_first_device_shows_its_recovery_code_and_syncs_once_it_is_saved() {
        let mut f = preparing();
        let code = RecoveryText::new("CODE".into());
        assert_eq!(
            f.keys_ready(Ok(KeyOutcome::NewRecovery(code.clone()))),
            None
        );
        assert_eq!(
            f.keys,
            KeyPhase::ShowRecovery {
                code,
                replaced: false
            }
        );
        assert_eq!(f.status, SyncStatus::NeedsKey);
        assert_eq!(f.indicator(), (Tone::Warn, SyncStatusText::NeedsKey));
        assert_eq!(f.begin_sync(), None, "no sync until the code is saved");
        assert_eq!(f.recovery_saved(), Some(account()));
        assert_eq!(f.keys, KeyPhase::Ready, "the code is gone for good");
        assert_eq!(f.status, SyncStatus::Syncing);
        assert_eq!(f.recovery_saved(), None, "a second click does nothing");
    }

    #[test]
    fn a_new_device_waits_for_approval_and_checks_again() {
        let mut f = preparing();
        let wait = KeyOutcome::AwaitingApproval {
            code: Some("ABCD-EFGH".into()),
            confirmed: false,
        };
        assert_eq!(f.keys_ready(Ok(wait.clone())), None);
        assert_eq!(f.status, SyncStatus::NeedsKey);
        assert_eq!(f.check_approval(), Some(account()));
        assert!(
            f.needs_keys(),
            "checking again runs the key step, not the sync"
        );
        assert_eq!(f.check_approval(), None, "already checking");
        // Not approved yet: still waiting, same code.
        assert_eq!(f.keys_ready(Ok(wait)), None);
        assert_eq!(
            f.keys,
            KeyPhase::AwaitingApproval {
                code: Some("ABCD-EFGH".into()),
                confirmed: false
            }
        );
        // The user compares the codes here too; only then can the key come in.
        assert!(f.begin_key_action());
        assert_eq!(f.key_done(Ok(KeyDone::PairingConfirmed)), None);
        assert_eq!(
            f.keys,
            KeyPhase::AwaitingApproval {
                code: Some("ABCD-EFGH".into()),
                confirmed: true
            }
        );
        f.check_approval();
        assert_eq!(f.keys_ready(Ok(KeyOutcome::Ready)), Some(account()));
    }

    #[test]
    fn a_recovery_code_unlocks_a_device_nobody_can_approve() {
        let mut f = preparing();
        f.keys_ready(Ok(KeyOutcome::AwaitingApproval {
            code: None,
            confirmed: false,
        }));
        assert!(f.begin_key_action());
        assert!(!f.begin_key_action(), "one key action at a time");
        assert_eq!(f.key_done(Err(SyncError::BadRecoveryCode)), None);
        assert_eq!(f.key_error, Some(SyncError::BadRecoveryCode));
        assert_eq!(f.status, SyncStatus::NeedsKey, "still waiting");
        assert!(f.begin_key_action());
        assert_eq!(f.key_error, None, "a new try clears the old error");
        assert_eq!(f.key_done(Ok(KeyDone::Recovered)), Some(account()));
        assert_eq!(f.keys, KeyPhase::Ready);
        assert_eq!(f.status, SyncStatus::Syncing);
    }

    #[test]
    fn a_regenerated_recovery_code_is_shown_without_stopping_the_sync() {
        let mut f = preparing();
        f.keys_ready(Ok(KeyOutcome::Ready));
        f.finished(Ok(SyncReport::default()));
        assert!(f.begin_key_action());
        let code = RecoveryText::new("NEW".into());
        assert_eq!(f.key_done(Ok(KeyDone::NewRecovery(code.clone()))), None);
        assert_eq!(
            f.keys,
            KeyPhase::ShowRecovery {
                code,
                replaced: true
            }
        );
        assert!(matches!(f.status, SyncStatus::UpToDate(_)));
        assert_eq!(f.recovery_saved(), None, "nothing was waiting on it");
        assert_eq!(f.keys, KeyPhase::Ready);
    }

    #[test]
    fn a_failed_key_step_can_be_retried() {
        let mut f = preparing();
        assert_eq!(f.keys_ready(Err(SyncError::Network)), None);
        assert_eq!(f.status, SyncStatus::Failed(SyncError::Network));
        assert_eq!(f.begin_sync(), Some(account()));
        assert!(f.needs_keys(), "the retry starts with the keys again");
    }

    #[test]
    fn sign_out_forgets_the_keys_and_drops_late_answers() {
        let mut f = preparing();
        f.keys_ready(Ok(KeyOutcome::Ready));
        f.key_view_ready(Ok(KeyView::default()));
        f.begin_key_action();
        f.sign_out();
        assert_eq!(f.keys, KeyPhase::Unknown);
        assert_eq!(f.key_view, None);
        assert!(!f.key_busy);
        assert_eq!(f.keys_ready(Ok(KeyOutcome::Ready)), None);
        assert_eq!(f.key_done(Ok(KeyDone::Recovered)), None);
        f.key_view_ready(Ok(KeyView::default()));
        assert_eq!(f.key_view, None);
        assert_eq!(f.status, SyncStatus::SignedOut);
    }

    fn listing(names: &[(&str, &str)]) -> KeyView {
        KeyView {
            devices: names
                .iter()
                .map(|(id, name)| DeviceRow {
                    id: (*id).into(),
                    name: (*name).into(),
                    this_device: *id == "me",
                })
                .collect(),
            pending: Vec::new(),
        }
    }

    #[test]
    fn a_changed_device_list_shows_a_notice_until_seen() {
        let mut f = preparing();
        f.keys_ready(Ok(KeyOutcome::Ready));
        f.key_view_ready(Ok(listing(&[("me", "desk"), ("b", "laptop")])));
        assert_eq!(f.device_notice, None, "the first list is the baseline");
        f.key_view_ready(Ok(listing(&[("me", "desk"), ("b", "laptop")])));
        assert_eq!(f.device_notice, None, "nothing changed");
        f.key_view_ready(Ok(listing(&[("me", "desk")])));
        assert_eq!(
            f.device_notice,
            Some(DeviceNotice {
                removed: vec!["laptop".into()],
                added: Vec::new(),
            })
        );
        f.key_view_ready(Ok(listing(&[("me", "desk"), ("c", "phone")])));
        assert_eq!(
            f.device_notice,
            Some(DeviceNotice {
                removed: vec!["laptop".into()],
                added: vec!["phone".into()],
            }),
            "changes add up until the user has seen them"
        );
        f.device_notice_seen();
        assert_eq!(f.device_notice, None);
        f.key_view_ready(Ok(listing(&[("me", "desk")])));
        assert_eq!(
            f.device_notice.as_ref().map(|n| n.removed.clone()),
            Some(vec!["phone".to_owned()])
        );
        f.sign_out();
        assert_eq!(f.device_notice, None);
    }

    #[test]
    fn a_device_added_then_removed_before_it_was_seen_is_only_shown_once() {
        let mut f = preparing();
        f.keys_ready(Ok(KeyOutcome::Ready));
        f.key_view_ready(Ok(listing(&[("me", "desk")])));
        f.key_view_ready(Ok(listing(&[("me", "desk"), ("b", "laptop")])));
        f.key_view_ready(Ok(listing(&[("me", "desk")])));
        assert_eq!(f.device_notice, None, "added then removed cancels out");
    }
}
