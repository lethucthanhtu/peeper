//! The signed-in session: tokens in memory, the refresh token in the OS credential store.
//!
//! Only the refresh token (with the account's id and email) is stored, under
//! [`SESSION_REF`]. The access token lives in memory and is renewed shortly before it expires or
//! when the server answers 401. Supabase rotates refresh tokens, so every refresh stores the new
//! one before anything else uses it.

use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use camdeck_core::ids::CredentialRef;
use camdeck_core::secret::{SecretError, SecretStore, SecretString};
use camdeck_core::sync::lock;
use secrecy::ExposeSecret as _;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use super::auth::{self, AuthError, Tokens};
use super::http::{ApiHttp, ApiRequest, ApiResponse};
use crate::sync_flow::Account;

/// Credential-store entry of the session.
pub const SESSION_REF: &str = "camdeck-sync/auth/session";
/// Renew the access token this many seconds before it expires.
const EARLY_REFRESH: u64 = 60;

#[derive(Serialize, Deserialize)]
struct Stored {
    refresh_token: String,
    user_id: String,
    email: String,
}

type Clock = Box<dyn Fn() -> u64 + Send + Sync>;

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// The session and the authenticated way to call the backend.
pub struct Sessions {
    http: Arc<dyn ApiHttp>,
    store: Arc<dyn SecretStore>,
    current: Mutex<Option<Tokens>>,
    clock: Clock,
}

impl Sessions {
    pub fn new(http: Arc<dyn ApiHttp>, store: Arc<dyn SecretStore>) -> Sessions {
        Sessions::with_clock(http, store, Box::new(unix_now))
    }

    pub fn with_clock(
        http: Arc<dyn ApiHttp>,
        store: Arc<dyn SecretStore>,
        clock: Clock,
    ) -> Sessions {
        Sessions {
            http,
            store,
            current: Mutex::new(None),
            clock,
        }
    }

    pub fn http(&self) -> &dyn ApiHttp {
        &*self.http
    }

    pub fn now(&self) -> u64 {
        (self.clock)()
    }

    fn entry() -> CredentialRef {
        CredentialRef::new(SESSION_REF)
    }

    fn save(&self, t: &Tokens) -> Result<(), SecretError> {
        let stored = Zeroizing::new(
            serde_json::to_string(&Stored {
                refresh_token: t.refresh_token.as_str().to_owned(),
                user_id: t.user_id.clone(),
                email: t.email.clone(),
            })
            .map_err(|_| SecretError::Unavailable("session encode".into()))?,
        );
        self.store
            .set(&Self::entry(), &SecretString::from(stored.as_str()))
    }

    /// Starts a session from a fresh sign-in and stores it.
    pub fn begin(&self, tokens: Tokens) -> Result<Account, SecretError> {
        self.save(&tokens)?;
        let account = Account {
            email: tokens.email.clone(),
        };
        *lock(&self.current) = Some(tokens);
        Ok(account)
    }

    /// The signed-in account, if any.
    pub fn account(&self) -> Option<Account> {
        lock(&self.current).as_ref().map(|t| Account {
            email: t.email.clone(),
        })
    }

    /// The signed-in account's id, if any.
    pub fn user_id(&self) -> Option<String> {
        lock(&self.current).as_ref().map(|t| t.user_id.clone())
    }

    /// Loads the stored session and renews it. A refused refresh (revoked, or used elsewhere)
    /// forgets it; when the server cannot be reached, the account stays signed in and the
    /// refresh is retried on the next call.
    pub fn restore(&self) -> Option<Account> {
        let raw = match self.store.get(&Self::entry()) {
            Ok(s) => s,
            Err(_) => return None,
        };
        let Ok(stored) = serde_json::from_str::<Stored>(raw.expose_secret()) else {
            self.forget();
            return None;
        };
        let stored_tokens = Tokens {
            access_token: Zeroizing::new(String::new()),
            refresh_token: Zeroizing::new(stored.refresh_token),
            expires_at: 0,
            user_id: stored.user_id,
            email: stored.email,
        };
        *lock(&self.current) = Some(stored_tokens);
        match self.renew_if(None) {
            Ok(_) | Err(AuthError::Network) => self.account(),
            Err(AuthError::Refused) => None,
        }
    }

    /// Renews the session under the lock. With `seen`, only if the current access token is
    /// still that one (another call may have renewed it meanwhile). Returns the access token.
    fn renew_if(&self, seen: Option<&str>) -> Result<Zeroizing<String>, AuthError> {
        let mut cur = lock(&self.current);
        let Some(t) = cur.as_ref() else {
            return Err(AuthError::Refused);
        };
        if let Some(seen) = seen
            && t.access_token.as_str() != seen
            && !t.access_token.is_empty()
        {
            return Ok(t.access_token.clone());
        }
        match auth::refresh(self.http(), &t.refresh_token, self.now()) {
            Ok(fresh) => {
                // A failed store write leaves the old token on disk; the next start then asks
                // for a new sign-in, which is safe. The error never holds the token.
                if let Err(e) = self.save(&fresh) {
                    tracing::warn!(error = %e, "could not store the renewed sync session");
                }
                let access = fresh.access_token.clone();
                *cur = Some(fresh);
                Ok(access)
            }
            Err(AuthError::Refused) => {
                *cur = None;
                drop(cur);
                self.delete_stored();
                Err(AuthError::Refused)
            }
            Err(e) => Err(e),
        }
    }

    /// A valid access token, renewed first if it expires within a minute.
    pub fn access_token(&self) -> Result<Zeroizing<String>, AuthError> {
        let current = {
            let cur = lock(&self.current);
            let t = cur.as_ref().ok_or(AuthError::Refused)?;
            (!t.access_token.is_empty() && t.expires_at > self.now() + EARLY_REFRESH)
                .then(|| t.access_token.clone())
        };
        match current {
            Some(a) => Ok(a),
            None => self.renew_if(None),
        }
    }

    /// Sends `req` with the session's bearer. A 401 renews the session once and retries; a
    /// second 401 is returned as it is.
    pub fn authed(&self, req: &ApiRequest) -> Result<ApiResponse, AuthError> {
        let token = self.access_token()?;
        let res = self
            .http
            .send(&req.clone().bearer(&token))
            .map_err(|_| AuthError::Network)?;
        if res.status != 401 {
            return Ok(res);
        }
        let token = self.renew_if(Some(&token))?;
        self.http
            .send(&req.clone().bearer(&token))
            .map_err(|_| AuthError::Network)
    }

    fn delete_stored(&self) {
        // Nothing stored is fine; a store that cannot delete leaves an entry whose refresh
        // token the server has already ended (or will refuse at the next start).
        let _ = self.store.delete(&Self::entry());
    }

    /// Drops the session here without telling the server.
    pub fn forget(&self) {
        *lock(&self.current) = None;
        self.delete_stored();
    }

    /// Ends every other session of the account on the server and keeps this one. Unlike
    /// [`Self::sign_out`] it reports failure: the caller relies on the others being gone.
    pub fn sign_out_others(&self) -> Result<(), AuthError> {
        let token = self.access_token()?;
        auth::logout_others(self.http(), &token)
    }

    /// Ends the session on the server (best effort) and forgets it here.
    pub fn sign_out(&self) {
        if let Ok(token) = self.access_token() {
            let _ = auth::logout(self.http(), &token);
        }
        self.forget();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cloud::mock::MockSupabase;
    use camdeck_core::secret::InMemorySecretStore;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn setup() -> (
        Arc<MockSupabase>,
        Arc<InMemorySecretStore>,
        Arc<AtomicU64>,
        Sessions,
    ) {
        let mock = Arc::new(MockSupabase::new());
        let store = Arc::new(InMemorySecretStore::new());
        let clock = Arc::new(AtomicU64::new(1_000));
        let c = clock.clone();
        let s = Sessions::with_clock(
            mock.clone(),
            store.clone(),
            Box::new(move || c.load(Ordering::SeqCst)),
        );
        (mock, store, clock, s)
    }

    fn sign_in(mock: &MockSupabase, s: &Sessions) -> Account {
        let code = mock.issue_code("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk");
        let t = auth::exchange(
            s.http(),
            &code,
            "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk",
            s.now(),
        )
        .unwrap();
        s.begin(t).unwrap()
    }

    fn stored(store: &InMemorySecretStore) -> Option<String> {
        store
            .get(&CredentialRef::new(SESSION_REF))
            .ok()
            .map(|s| s.expose_secret().to_owned())
    }

    #[test]
    fn the_store_keeps_only_the_refresh_token_and_a_restart_restores_the_account() {
        let (mock, store, _, s) = setup();
        let account = sign_in(&mock, &s);
        assert_eq!(account.email, MockSupabase::EMAIL);
        let saved = stored(&store).unwrap();
        assert!(saved.contains("refresh_token"));
        assert!(!saved.contains("access_token"));

        // A new run: same store, nothing in memory.
        let again = Sessions::with_clock(mock.clone(), store.clone(), Box::new(|| 1_000));
        assert_eq!(again.restore(), Some(account));
        // The refresh token rotated and the new one is stored.
        assert_ne!(stored(&store).unwrap(), saved);
        assert!(again.access_token().is_ok());
    }

    #[test]
    fn an_expiring_access_token_is_renewed_before_use() {
        let (mock, _, clock, s) = setup();
        sign_in(&mock, &s);
        let first = s.access_token().unwrap();
        clock.fetch_add(3600 - 30, Ordering::SeqCst);
        let second = s.access_token().unwrap();
        assert_ne!(first.as_str(), second.as_str());
        assert_eq!(mock.refreshes(), 1);
    }

    #[test]
    fn a_401_renews_once_and_retries() {
        let (mock, _, _, s) = setup();
        sign_in(&mock, &s);
        mock.expire_access();
        let res = s
            .authed(&ApiRequest::rest_get("account_epoch?select=epoch"))
            .unwrap();
        assert_eq!(res.status, 200);
        assert_eq!(mock.refreshes(), 1);
    }

    #[test]
    fn a_refused_refresh_signs_out_and_deletes_the_stored_session() {
        let (mock, store, _, s) = setup();
        sign_in(&mock, &s);
        mock.revoke_refresh();
        mock.expire_access();
        let err = s
            .authed(&ApiRequest::rest_get("account_epoch?select=epoch"))
            .unwrap_err();
        assert_eq!(err, AuthError::Refused);
        assert_eq!(s.account(), None);
        assert_eq!(stored(&store), None);

        let again = Sessions::with_clock(mock.clone(), store.clone(), Box::new(|| 1_000));
        assert_eq!(again.restore(), None);
    }

    #[test]
    fn offline_at_start_keeps_the_account_and_a_bad_stored_value_is_dropped() {
        let (mock, store, _, s) = setup();
        let account = sign_in(&mock, &s);
        mock.fail_next(503);
        let again = Sessions::with_clock(mock.clone(), store.clone(), Box::new(|| 1_000));
        assert_eq!(again.restore(), Some(account));
        assert!(stored(&store).is_some());

        store
            .set(
                &CredentialRef::new(SESSION_REF),
                &SecretString::from("not json"),
            )
            .unwrap();
        let broken = Sessions::with_clock(mock.clone(), store.clone(), Box::new(|| 1_000));
        assert_eq!(broken.restore(), None);
        assert_eq!(stored(&store), None);
    }

    #[test]
    fn sign_out_revokes_on_the_server_and_deletes_the_token() {
        let (mock, store, _, s) = setup();
        sign_in(&mock, &s);
        s.sign_out();
        assert_eq!(mock.logouts(), 1);
        assert_eq!(s.account(), None);
        assert_eq!(stored(&store), None);
        // The old refresh token is dead on the server too.
        let again = Sessions::with_clock(mock.clone(), store.clone(), Box::new(|| 1_000));
        assert_eq!(again.restore(), None);
    }
}
