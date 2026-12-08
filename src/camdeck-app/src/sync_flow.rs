//! Sign-in and sync flow (ADR-0061): the state machine behind "sign in once and everything comes
//! down", and the seams the real service plugs into later.
//!
//! This module has no crypto and no network. [`SyncService`] is the seam for the account and the
//! sync itself, [`KeyStep`] is the seam for unlocking the synced data on this PC (ADR-0051, still
//! Proposed; the passphrase-or-device-key choice is pending Q-11). The production build ships
//! [`DisabledSyncService`], which never leaves the PC; tests use [`FakeSyncService`].

use std::sync::Mutex;

use camdeck_core::secret::SecretString;
use camdeck_core::sync::lock;
use secrecy::ExposeSecret as _;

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

/// What one finished sync moved.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SyncReport {
    pub pulled: usize,
    pub pushed: usize,
}

/// Why a sign-in or a sync failed. The UI maps each to a sentence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncError {
    /// This build has no sync service.
    Unavailable,
    /// The service refused the e-mail or password.
    BadCredentials,
    /// The service could not be reached.
    Network,
    /// The synced data could not be unlocked on this PC.
    Key,
}

/// The account and sync service. Calls block, so the app runs them off the UI thread.
pub trait SyncService: Send + Sync {
    /// Whether this build can sign in at all.
    fn available(&self) -> bool;
    /// The account a previous run left signed in, if any.
    fn session(&self) -> Option<Account>;
    fn sign_in(&self, email: &str, password: &SecretString) -> Result<Account, SyncError>;
    fn sign_out(&self);
    /// What a first sync of `account` would bring down.
    fn preview(&self, account: &Account) -> Result<Preview, SyncError>;
    fn sync(&self, account: &Account) -> Result<SyncReport, SyncError>;
}

/// The step that makes the synced data readable on this PC. Pending Q-11: the real step is either
/// a passphrase (option A) or a key from another device (option B). Nothing here asks the user for
/// anything or calls any crypto.
pub trait KeyStep: Send + Sync {
    fn unlock(&self, account: &Account) -> Result<(), SyncError>;
}

/// The placeholder key step: it unlocks nothing and always lets the flow go on. Replace it when
/// Q-11 is decided.
#[derive(Clone, Copy, Debug, Default)]
pub struct PassphraseKeyStep;

impl KeyStep for PassphraseKeyStep {
    fn unlock(&self, _account: &Account) -> Result<(), SyncError> {
        Ok(())
    }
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
    fn sign_in(&self, _: &str, _: &SecretString) -> Result<Account, SyncError> {
        Err(SyncError::Unavailable)
    }
    fn sign_out(&self) {}
    fn preview(&self, _: &Account) -> Result<Preview, SyncError> {
        Err(SyncError::Unavailable)
    }
    fn sync(&self, _: &Account) -> Result<SyncReport, SyncError> {
        Err(SyncError::Unavailable)
    }
}

/// An in-memory service for tests: one account, scripted answers, a log of calls.
pub struct FakeSyncService {
    email: String,
    password: String,
    pub preview_data: Preview,
    pub report: SyncReport,
    inner: Mutex<FakeInner>,
}

#[derive(Default)]
struct FakeInner {
    session: Option<Account>,
    /// Errors the next syncs fail with, oldest first.
    sync_errors: Vec<SyncError>,
    calls: Vec<&'static str>,
}

impl FakeSyncService {
    pub fn new(email: &str, password: &str) -> FakeSyncService {
        FakeSyncService {
            email: email.to_owned(),
            password: password.to_owned(),
            preview_data: Preview {
                cameras: 2,
                accounts: 1,
                preferences: 6,
            },
            report: SyncReport {
                pulled: 9,
                pushed: 0,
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

    /// The next sync fails with `e`.
    pub fn fail_next_sync(&self, e: SyncError) {
        lock(&self.inner).sync_errors.push(e);
    }

    /// The calls made so far, in order.
    pub fn calls(&self) -> Vec<&'static str> {
        lock(&self.inner).calls.clone()
    }
}

impl SyncService for FakeSyncService {
    fn available(&self) -> bool {
        true
    }
    fn session(&self) -> Option<Account> {
        let mut i = lock(&self.inner);
        i.calls.push("session");
        i.session.clone()
    }
    fn sign_in(&self, email: &str, password: &SecretString) -> Result<Account, SyncError> {
        let mut i = lock(&self.inner);
        i.calls.push("sign_in");
        if email != self.email || password.expose_secret() != self.password {
            return Err(SyncError::BadCredentials);
        }
        let account = Account {
            email: email.to_owned(),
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
    fn sync(&self, _: &Account) -> Result<SyncReport, SyncError> {
        let mut i = lock(&self.inner);
        i.calls.push("sync");
        if i.sync_errors.is_empty() {
            Ok(self.report)
        } else {
            Err(i.sync_errors.remove(0))
        }
    }
}

/// The whole sign-in step the runtime runs off the UI thread: sign in, unlock, preview.
pub fn run_sign_in(
    service: &dyn SyncService,
    key: &dyn KeyStep,
    email: &str,
    password: &SecretString,
) -> Result<(Account, Preview), SyncError> {
    let account = service.sign_in(email, password)?;
    if let Err(e) = key.unlock(&account) {
        // A half signed-in account would sync nothing readable; start clean.
        service.sign_out();
        return Err(e);
    }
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
    /// A sign-in or a sync failed.
    Failed(SyncError),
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
}

impl Default for SyncFlow {
    fn default() -> Self {
        SyncFlow {
            available: false,
            status: SyncStatus::SignedOut,
            account: None,
            preview: None,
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
    pub fn begin_sign_in(&mut self, email: &str) -> bool {
        if !self.available || self.busy() || self.account.is_some() || email.trim().is_empty() {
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

    /// "Sync now" or "Try again". Returns the account to sync.
    pub fn begin_sync(&mut self) -> Option<Account> {
        if self.busy() {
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

    pub fn sign_out(&mut self) {
        self.account = None;
        self.preview = None;
        self.status = SyncStatus::SignedOut;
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
    Failed,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secret(s: &str) -> SecretString {
        SecretString::from(s.to_owned())
    }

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
        assert_eq!(
            s.sign_in("a@b.c", &secret("x")),
            Err(SyncError::Unavailable)
        );
    }

    #[test]
    fn the_placeholder_key_step_lets_the_flow_go_on() {
        let account = Account {
            email: "a@b.c".into(),
        };
        assert_eq!(PassphraseKeyStep.unlock(&account), Ok(()));
    }

    #[test]
    fn a_sign_in_signs_in_unlocks_and_previews() {
        let svc = FakeSyncService::new("a@b.c", "pw");
        let (account, preview) =
            run_sign_in(&svc, &PassphraseKeyStep, "a@b.c", &secret("pw")).unwrap();
        assert_eq!(account.email, "a@b.c");
        assert_eq!(preview, svc.preview_data);
        assert_eq!(svc.calls(), ["sign_in", "preview"]);
    }

    #[test]
    fn a_wrong_password_stops_before_the_key_step() {
        let svc = FakeSyncService::new("a@b.c", "pw");
        let r = run_sign_in(&svc, &PassphraseKeyStep, "a@b.c", &secret("nope"));
        assert_eq!(r, Err(SyncError::BadCredentials));
        assert_eq!(svc.calls(), ["sign_in"]);
    }

    #[test]
    fn a_key_step_failure_signs_the_half_signed_in_account_out() {
        struct Locked;
        impl KeyStep for Locked {
            fn unlock(&self, _: &Account) -> Result<(), SyncError> {
                Err(SyncError::Key)
            }
        }
        let svc = FakeSyncService::new("a@b.c", "pw");
        let r = run_sign_in(&svc, &Locked, "a@b.c", &secret("pw"));
        assert_eq!(r, Err(SyncError::Key));
        assert_eq!(svc.calls(), ["sign_in", "sign_out"]);
        assert!(svc.session().is_none());
    }

    #[test]
    fn the_flow_starts_signed_out_and_unavailable() {
        let f = SyncFlow::default();
        assert_eq!(f.status, SyncStatus::SignedOut);
        assert_eq!(f.indicator(), (Tone::Idle, SyncStatusText::Unavailable));
        assert!(!f.busy());
    }

    #[test]
    fn it_cannot_sign_in_while_unavailable_or_busy_or_with_no_email() {
        let mut f = SyncFlow::default();
        assert!(!f.begin_sign_in("a@b.c"));
        let mut f = ready();
        assert!(!f.begin_sign_in("  "));
        assert!(f.begin_sign_in("a@b.c"));
        assert!(!f.begin_sign_in("a@b.c"), "a second click while signing in");
    }

    #[test]
    fn a_sign_in_goes_on_to_sync_by_itself_and_keeps_the_preview() {
        let mut f = ready();
        f.begin_sign_in("a@b.c");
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
        f.finished(Ok(SyncReport {
            pulled: 9,
            pushed: 0,
        }));
        assert_eq!(
            f.status,
            SyncStatus::UpToDate(SyncReport {
                pulled: 9,
                pushed: 0
            })
        );
        assert_eq!(f.indicator(), (Tone::Good, SyncStatusText::UpToDate));
    }

    #[test]
    fn a_failed_sign_in_keeps_no_account_and_has_no_retry() {
        let mut f = ready();
        f.begin_sign_in("a@b.c");
        assert_eq!(f.signed_in(Err(SyncError::BadCredentials)), None);
        assert_eq!(f.status, SyncStatus::Failed(SyncError::BadCredentials));
        assert_eq!(f.account, None);
        assert_eq!(f.begin_sync(), None, "nothing to retry without an account");
        assert!(f.begin_sign_in("a@b.c"), "the form takes a new try");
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
        assert_eq!(f.indicator(), (Tone::Bad, SyncStatusText::Failed));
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
        let svc = FakeSyncService::new("a@b.c", "pw");
        let account = Account {
            email: "a@b.c".into(),
        };
        svc.fail_next_sync(SyncError::Network);
        assert_eq!(svc.sync(&account), Err(SyncError::Network));
        assert_eq!(svc.sync(&account), Ok(svc.report));
    }
}
