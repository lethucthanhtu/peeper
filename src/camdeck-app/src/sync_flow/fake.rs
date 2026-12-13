//! The in-memory sync service the tests use.

use std::sync::Mutex;

use camdeck_core::sync::lock;

use super::{Account, Preview, SyncError, SyncService};

/// An in-memory service for tests: one account, scripted answers, a log of calls. Test-only, so
/// a release build cannot be wired to it by mistake.
pub struct FakeSyncService {
    email: String,
    pub preview_data: Preview,
    inner: Mutex<FakeInner>,
}

#[derive(Default)]
struct FakeInner {
    session: Option<Account>,
    /// The error the next sign-in fails with.
    sign_in_error: Option<SyncError>,
    /// Errors the next syncs fail with, oldest first.
    sync_errors: Vec<SyncError>,
    calls: Vec<&'static str>,
}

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
