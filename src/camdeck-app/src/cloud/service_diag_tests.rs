//! Each sign-in failure yields its reason code, and the sign-in log holds no secret.

use super::*;
use crate::cloud::diag::tests::capture;
use crate::cloud::http::{ApiHttp, ApiRequest, ApiResponse, NetError};
use camdeck_core::secret::{SecretError, SecretStore, SecretString};

/// The reason an attempt failed with, and the error the UI shows.
fn failure(sync: &SupabaseSync) -> (SyncError, Reason) {
    let (_, error, reason) = sync.attempt().unwrap_err();
    (error, reason)
}

/// Sign-in over `http` and `store`; the browser still gets its codes from `mock`.
fn sync_over(
    mock: Arc<MockSupabase>,
    http: Arc<dyn ApiHttp>,
    store: Arc<dyn SecretStore>,
    act: Act,
) -> SupabaseSync {
    let browser = Arc::new(FakeBrowser {
        mock,
        act,
        opened: Mutex::new(Vec::new()),
    });
    let sessions = Arc::new(Sessions::new(http, store));
    SupabaseSync::new(sessions, BASE.into(), Box::new(browser))
        .with_timeout(Duration::from_secs(10))
}

/// Every request fails the same way before any answer.
struct Down(NetError);

impl ApiHttp for Down {
    fn send(&self, _: &ApiRequest) -> Result<ApiResponse, NetError> {
        Err(self.0.clone())
    }
}

/// A credential store that cannot be written.
struct ReadOnly;

impl SecretStore for ReadOnly {
    fn get(&self, _: &CredentialRef) -> Result<SecretString, SecretError> {
        Err(SecretError::NotFound)
    }
    fn set(&self, _: &CredentialRef, _: &SecretString) -> Result<(), SecretError> {
        Err(SecretError::Unavailable("5".into()))
    }
    fn delete(&self, _: &CredentialRef) -> Result<(), SecretError> {
        Ok(())
    }
}

fn down(e: NetError) -> SupabaseSync {
    let mock = Arc::new(MockSupabase::new());
    let store = Arc::new(InMemorySecretStore::new());
    sync_over(mock, Arc::new(Down(e)), store, Act::Approve)
}

#[test]
fn a_browser_that_does_not_start_is_browser_launch() {
    struct Broken;
    impl Browser for Broken {
        fn open(&self, _: &str) -> io::Result<()> {
            Err(io::Error::from_raw_os_error(2))
        }
    }
    let mock = Arc::new(MockSupabase::new());
    let sessions = Arc::new(Sessions::new(mock, Arc::new(InMemorySecretStore::new())));
    let sync = SupabaseSync::new(sessions, BASE.into(), Box::new(Broken));
    assert_eq!(failure(&sync), (SyncError::Network, Reason::BrowserLaunch));
}

#[test]
fn no_answer_in_time_is_timeout() {
    let s = setup(Act::Nothing);
    let sync = s.sync.with_timeout(Duration::from_millis(100));
    assert_eq!(failure(&sync), (SyncError::Cancelled, Reason::Timeout));
}

#[test]
fn a_cancelled_sign_in_is_cancelled() {
    let s = setup(Act::Nothing);
    s.sync.cancel_sign_in();
    assert_eq!(failure(&s.sync), (SyncError::Cancelled, Reason::Cancelled));
}

#[test]
fn an_error_from_the_provider_is_denied() {
    let s = setup(Act::Deny);
    assert_eq!(
        failure(&s.sync),
        (SyncError::BadCredentials, Reason::Denied)
    );
}

#[test]
fn a_refused_exchange_names_its_status() {
    let s = setup(Act::WrongCode);
    assert_eq!(
        failure(&s.sync),
        (SyncError::BadCredentials, Reason::ExchangeHttp(400))
    );
    let s = setup(Act::Approve);
    s.mock.fail_next(503);
    assert_eq!(
        failure(&s.sync),
        (SyncError::Network, Reason::ExchangeHttp(503))
    );
}

#[test]
fn transport_failures_are_told_apart() {
    assert_eq!(
        failure(&down(NetError::Tls)),
        (SyncError::Network, Reason::Tls)
    );
    assert_eq!(
        failure(&down(NetError::Offline)),
        (SyncError::Network, Reason::Offline)
    );
    assert_eq!(
        failure(&down(NetError::Other("x".into()))),
        (SyncError::Network, Reason::Network)
    );
    assert_eq!(
        failure(&down(NetError::TooLarge)),
        (SyncError::Network, Reason::ExchangeAnswer)
    );
    let s = setup(Act::Approve);
    s.mock.offline_next();
    assert_eq!(failure(&s.sync), (SyncError::Network, Reason::Offline));
}

#[test]
fn a_session_that_cannot_be_stored_is_store_write() {
    let mock = Arc::new(MockSupabase::new());
    let sync = sync_over(mock.clone(), mock, Arc::new(ReadOnly), Act::Approve);
    assert_eq!(failure(&sync), (SyncError::Network, Reason::StoreWrite));
}

#[test]
fn the_sign_in_log_holds_no_address_code_token_or_account() {
    let s = setup(Act::Approve);
    let (account, mut log) = capture(|| s.sync.sign_in());
    assert_eq!(account.unwrap().email, MockSupabase::EMAIL);
    for act in [Act::WrongCode, Act::Deny] {
        let s = setup(act);
        let (r, more) = capture(|| s.sync.sign_in());
        assert!(r.is_err());
        log.push_str(&more);
    }
    let (r, more) = capture(|| down(NetError::Other("os error 12007".into())).sign_in());
    assert!(r.is_err());
    log.push_str(&more);

    assert!(
        log.contains("sign-in start") && log.contains("session stored"),
        "{log}"
    );
    assert!(log.contains("reason=exchange_http_400") && log.contains("reason=denied"));
    let opened = s.browser.opened.lock().unwrap()[0].clone();
    let state = opened.split("state%3D").nth(1).unwrap();
    let state = state.split('&').next().unwrap();
    let challenge = opened.split("code_challenge=").nth(1).unwrap();
    let challenge = challenge.split('&').next().unwrap();
    let markers = [
        state,
        challenge,
        "code-",
        "state",
        "code=",
        "challenge",
        "verifier",
        "http:",
        "https:",
        "example.test",
        "auth/",
        "access-",
        "refresh-",
        "bearer",
        "12007",
        MockSupabase::EMAIL,
        MockSupabase::USER,
    ];
    for marker in markers {
        assert!(
            !log.contains(marker),
            "{marker:?} leaked into the log:\n{log}"
        );
    }
}
