//! [`SyncService`] on Supabase: Google sign-in through the system browser (PKCE with a loopback
//! redirect), the stored session, and what the account holds.
//!
//! Records move through [`crate::record_sync`] (ADR-0063); [`SyncService::check`] only confirms
//! that the account still answers before a round.

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use camdeck_sync::keys::KeyDirectory as _;

use super::auth::{self, AuthError};
use super::diag::{self, Reason};
use super::directory::SupabaseDirectory;
use super::loopback::{CallbackError, Loopback};
use super::pkce::{Pkce, random_state};
use super::session::Sessions;
use crate::sync_flow::{Account, Preview, SyncError, SyncService};

/// How long the browser sign-in may take.
pub const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(180);

/// Opens an address in the user's browser. A seam, so tests do not start a real browser.
pub trait Browser: Send + Sync {
    fn open(&self, url: &str) -> io::Result<()>;
}

/// [`Browser`] over `ShellExecuteW` with the "open" verb (the default browser).
#[derive(Clone, Copy, Debug, Default)]
pub struct ShellBrowser;

impl Browser for ShellBrowser {
    #[allow(unsafe_code)] // one FFI call; see the SAFETY note.
    fn open(&self, url: &str) -> io::Result<()> {
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        use windows::core::{HSTRING, PCWSTR};

        // Only our own https sign-in address is ever opened, never a file or another scheme.
        if !url.starts_with("https://") || url.contains('\0') {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "not an https address",
            ));
        }
        let target = HSTRING::from(url);
        // SAFETY: `target` and the verb are NUL-terminated UTF-16 strings that live for the whole
        // call; the parent window, parameters and directory are null, which the function allows.
        let result = unsafe {
            ShellExecuteW(
                None,
                &HSTRING::from("open"),
                &target,
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        // A value above 32 is success; anything else is an error code (SE_ERR_*, ERROR_*).
        let code = result.0 as isize;
        if code > 32 {
            Ok(())
        } else {
            // The code is kept as the OS error, so the log can show it without the address.
            Err(io::Error::from_raw_os_error(code as i32))
        }
    }
}

/// The sync service of a build that has a sync backend.
pub struct SupabaseSync {
    sessions: Arc<Sessions>,
    directory: SupabaseDirectory,
    browser: Box<dyn Browser>,
    /// `https://<host>`, where the browser starts the sign-in.
    base: String,
    timeout: Duration,
    cancel: AtomicBool,
}

/// A failed sign-in step: its name for the log, the error shown and why it failed.
type Failure = (&'static str, SyncError, Reason);

fn callback_error(e: CallbackError) -> Failure {
    let (error, reason) = match e {
        CallbackError::Timeout => (SyncError::Cancelled, Reason::Timeout),
        CallbackError::Cancelled => (SyncError::Cancelled, Reason::Cancelled),
        CallbackError::Denied => (SyncError::BadCredentials, Reason::Denied),
        CallbackError::Io => (SyncError::Network, Reason::CallbackIo),
    };
    ("callback", error, reason)
}

impl SupabaseSync {
    pub fn new(sessions: Arc<Sessions>, base: String, browser: Box<dyn Browser>) -> SupabaseSync {
        SupabaseSync {
            directory: SupabaseDirectory::new(sessions.clone()),
            sessions,
            browser,
            base,
            timeout: SIGN_IN_TIMEOUT,
            cancel: AtomicBool::new(false),
        }
    }

    /// A shorter sign-in wait, for tests.
    pub fn with_timeout(mut self, timeout: Duration) -> SupabaseSync {
        self.timeout = timeout;
        self
    }

    /// The sign-in steps. Logs carry step names, the port and codes only: never the address,
    /// `state`, `code` or tokens.
    fn attempt(&self) -> Result<Account, Failure> {
        use SyncError::Network;
        let random = ("random", Network, Reason::RandomSource);
        let pkce = Pkce::generate().ok_or(random)?;
        let state = random_state().ok_or(random)?;
        let loopback =
            Loopback::bind(state).map_err(|_| ("listener", Network, Reason::ListenerBind))?;
        tracing::info!(target: "sync", port = loopback.port(), "sign-in listener bound");
        let url = format!(
            "{}{}",
            self.base,
            auth::authorize_path(&loopback.redirect_uri(), pkce.challenge())
        );
        self.browser.open(&url).map_err(|e| {
            tracing::warn!(target: "sync", os_error = ?e.raw_os_error(), "browser launch failed");
            ("browser", Network, Reason::BrowserLaunch)
        })?;
        tracing::info!(target: "sync", "browser launched");
        let code = loopback
            .wait(self.timeout, &self.cancel)
            .map_err(callback_error)?;
        tracing::info!(target: "sync", "sign-in callback received");
        let tokens = auth::exchange(
            self.sessions.http(),
            &code,
            pkce.verifier(),
            self.sessions.now(),
        )
        .map_err(|f| match f.kind {
            AuthError::Refused => ("exchange", SyncError::BadCredentials, f.reason),
            AuthError::Network => ("exchange", Network, f.reason),
        })?;
        tracing::info!(target: "sync", "token exchange ok");
        let account = self
            .sessions
            .begin(tokens)
            .map_err(|_| ("store", Network, Reason::StoreWrite))?;
        tracing::info!(target: "sync", "session stored");
        Ok(account)
    }

    /// A failed call either because the session ended (sign in again) or for any other reason.
    fn call_error(&self) -> SyncError {
        if self.sessions.account().is_none() {
            SyncError::BadCredentials
        } else {
            SyncError::Network
        }
    }
}

impl SyncService for SupabaseSync {
    fn available(&self) -> bool {
        true
    }

    fn session(&self) -> Option<Account> {
        self.sessions.account().or_else(|| self.sessions.restore())
    }

    fn sign_in(&self) -> Result<Account, SyncError> {
        self.cancel.store(false, Ordering::SeqCst);
        diag::LAST.clear();
        tracing::info!(target: "sync", "sign-in start");
        self.attempt()
            .map_err(|(step, error, reason)| diag::fail(step, error, reason))
    }

    fn cancel_sign_in(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }

    fn sign_out(&self) {
        self.sessions.sign_out();
    }

    fn preview(&self, _account: &Account) -> Result<Preview, SyncError> {
        let kinds = self
            .directory
            .record_kinds()
            .map_err(|_| self.call_error())?;
        let mut p = Preview::default();
        for kind in kinds {
            match kind.as_str() {
                "camera" => p.cameras += 1,
                "bridge_account" => p.accounts += 1,
                _ => p.preferences += 1,
            }
        }
        Ok(p)
    }

    fn check(&self, _account: &Account) -> Result<(), SyncError> {
        self.directory.epoch().map_err(|_| self.call_error())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cloud::mock::MockSupabase;
    use crate::cloud::session::SESSION_REF;
    use crate::cloud::wire::{parse_query, single};
    use camdeck_core::ids::CredentialRef;
    use camdeck_core::secret::{InMemorySecretStore, SecretStore as _};
    use std::io::{Read as _, Write as _};
    use std::net::TcpStream;
    use std::sync::Mutex;

    const BASE: &str = "https://project.example.test";

    /// What the browser does after the user picks a Google account.
    #[derive(Clone, Copy)]
    enum Act {
        /// Come back with a code for the challenge in the address.
        Approve,
        /// Come back with another `state`.
        WrongState,
        /// Come back with a code for some other challenge.
        WrongCode,
        /// Never come back.
        Nothing,
        /// Come back with an error from the provider.
        Deny,
    }

    struct FakeBrowser {
        mock: Arc<MockSupabase>,
        act: Act,
        opened: Mutex<Vec<String>>,
    }

    fn get(url: &str) {
        let rest = url.strip_prefix("http://127.0.0.1:").unwrap();
        let (port, path) = rest.split_once('/').unwrap();
        let mut s = TcpStream::connect(("127.0.0.1", port.parse::<u16>().unwrap())).unwrap();
        write!(s, "GET /{path} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").unwrap();
        let mut out = String::new();
        let _ = s.read_to_string(&mut out);
    }

    impl Browser for Arc<FakeBrowser> {
        fn open(&self, url: &str) -> io::Result<()> {
            self.opened.lock().unwrap().push(url.to_owned());
            let query = url.split_once('?').unwrap().1;
            let q = parse_query(query).unwrap();
            let redirect = single(&q, "redirect_to").unwrap().to_owned();
            let challenge = single(&q, "code_challenge").unwrap().to_owned();
            assert_eq!(single(&q, "provider"), Some("google"));
            assert_eq!(single(&q, "code_challenge_method"), Some("s256"));
            let code = match self.act {
                Act::Approve | Act::WrongState | Act::Deny => {
                    self.mock.issue_code_for_challenge(&challenge)
                }
                Act::WrongCode => self.mock.issue_code_for_challenge("other"),
                Act::Nothing => return Ok(()),
            };
            let target = match self.act {
                Act::WrongState => {
                    let base = redirect.split_once("?state=").unwrap().0;
                    format!("{base}?state=forged&code={code}")
                }
                Act::Deny => format!("{redirect}&error=access_denied"),
                _ => format!("{redirect}&code={code}"),
            };
            std::thread::spawn(move || get(&target));
            Ok(())
        }
    }

    #[path = "../../service_diag_tests.rs"]
    mod diag_tests;

    struct Setup {
        mock: Arc<MockSupabase>,
        store: Arc<InMemorySecretStore>,
        browser: Arc<FakeBrowser>,
        sync: SupabaseSync,
    }

    fn setup(act: Act) -> Setup {
        let mock = Arc::new(MockSupabase::new());
        let store = Arc::new(InMemorySecretStore::new());
        let sessions = Arc::new(Sessions::new(mock.clone(), store.clone()));
        let browser = Arc::new(FakeBrowser {
            mock: mock.clone(),
            act,
            opened: Mutex::new(Vec::new()),
        });
        let sync = SupabaseSync::new(sessions, BASE.into(), Box::new(browser.clone()))
            .with_timeout(Duration::from_secs(10));
        Setup {
            mock,
            store,
            browser,
            sync,
        }
    }

    #[test]
    fn sign_in_opens_google_and_finishes_on_the_loopback_redirect() {
        let s = setup(Act::Approve);
        assert!(s.sync.available());
        assert_eq!(s.sync.session(), None);
        let account = s.sync.sign_in().unwrap();
        assert_eq!(account.email, MockSupabase::EMAIL);
        let opened = s.browser.opened.lock().unwrap().clone();
        assert_eq!(opened.len(), 1);
        assert!(opened[0].starts_with(&format!("{BASE}/auth/v1/authorize?provider=google")));
        assert!(opened[0].contains("redirect_to=http%3A%2F%2F127.0.0.1%3A"));
        assert!(s.store.get(&CredentialRef::new(SESSION_REF)).is_ok());
        assert_eq!(s.sync.session(), Some(account));
    }

    #[test]
    fn a_forged_state_or_a_code_for_another_sign_in_is_refused() {
        // A forged state is answered 400 and ignored; the sign-in then only ends by timeout.
        let mut s = setup(Act::WrongState);
        s.sync = s.sync.with_timeout(Duration::from_millis(500));
        assert_eq!(s.sync.sign_in().unwrap_err(), SyncError::Cancelled);
        assert_eq!(s.sync.session(), None);
        let s = setup(Act::WrongCode);
        assert_eq!(s.sync.sign_in().unwrap_err(), SyncError::BadCredentials);
        assert_eq!(s.sync.session(), None);
        assert!(s.store.get(&CredentialRef::new(SESSION_REF)).is_err());
    }

    #[test]
    fn a_sign_in_can_be_cancelled_and_times_out() {
        let s = Arc::new(setup(Act::Nothing));
        let t = s.clone();
        let h = std::thread::spawn(move || t.sync.sign_in());
        while s.browser.opened.lock().unwrap().is_empty() {
            std::thread::sleep(Duration::from_millis(10));
        }
        s.sync.cancel_sign_in();
        assert_eq!(h.join().unwrap().unwrap_err(), SyncError::Cancelled);

        let mut s = setup(Act::Nothing);
        s.sync = s.sync.with_timeout(Duration::from_millis(100));
        assert_eq!(s.sync.sign_in().unwrap_err(), SyncError::Cancelled);
    }

    #[test]
    fn a_failing_browser_is_a_network_error() {
        struct Broken;
        impl Browser for Broken {
            fn open(&self, _: &str) -> io::Result<()> {
                Err(io::Error::other("no browser"))
            }
        }
        let mock = Arc::new(MockSupabase::new());
        let sessions = Arc::new(Sessions::new(mock, Arc::new(InMemorySecretStore::new())));
        let sync = SupabaseSync::new(sessions, BASE.into(), Box::new(Broken));
        assert_eq!(sync.sign_in().unwrap_err(), SyncError::Network);
    }

    #[test]
    fn preview_counts_records_by_kind_without_reading_them() {
        let s = setup(Act::Approve);
        let account = s.sync.sign_in().unwrap();
        assert_eq!(s.sync.preview(&account).unwrap(), Preview::default());
        s.mock
            .set_records(&["camera", "camera", "bridge_account", "prefs", "layout"]);
        assert_eq!(
            s.sync.preview(&account).unwrap(),
            Preview {
                cameras: 2,
                accounts: 1,
                preferences: 2
            }
        );
    }

    #[test]
    fn check_needs_a_reachable_account() {
        let s = setup(Act::Approve);
        let account = s.sync.sign_in().unwrap();
        assert_eq!(s.sync.check(&account), Ok(()));
        s.mock.fail_next(503);
        assert_eq!(s.sync.check(&account).unwrap_err(), SyncError::Network);
    }

    #[test]
    fn a_revoked_session_asks_for_a_new_sign_in() {
        let s = setup(Act::Approve);
        let account = s.sync.sign_in().unwrap();
        s.mock.revoke_refresh();
        s.mock.expire_access();
        assert_eq!(
            s.sync.check(&account).unwrap_err(),
            SyncError::BadCredentials
        );
        assert_eq!(s.sync.session(), None);
    }

    #[test]
    fn sign_out_ends_the_session_on_the_server_and_here() {
        let s = setup(Act::Approve);
        s.sync.sign_in().unwrap();
        s.sync.sign_out();
        assert_eq!(s.mock.logouts(), 1);
        assert_eq!(s.sync.session(), None);
        assert!(s.store.get(&CredentialRef::new(SESSION_REF)).is_err());
    }
}
