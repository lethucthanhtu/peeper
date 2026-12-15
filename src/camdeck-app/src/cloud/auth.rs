//! Supabase Auth (GoTrue) calls: the PKCE code exchange, refresh and logout.

use std::fmt;

use serde::Deserialize;
use zeroize::Zeroizing;

use super::diag::{self, Reason};
use super::http::{ApiHttp, ApiRequest, NetError};
use super::wire::pct_encode;

/// A session. `Debug` shows neither token.
#[derive(Clone)]
pub struct Tokens {
    pub access_token: Zeroizing<String>,
    pub refresh_token: Zeroizing<String>,
    /// Unix seconds when the access token expires.
    pub expires_at: u64,
    pub user_id: String,
    pub email: String,
}

impl fmt::Debug for Tokens {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Tokens")
            .field("access_token", &"<redacted>")
            .field("refresh_token", &"<redacted>")
            .field("expires_at", &self.expires_at)
            .finish_non_exhaustive()
    }
}

/// Why an auth call failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthError {
    /// The server refused it (bad or used code, revoked or reused refresh token): sign in again.
    Refused,
    /// No usable answer: offline, TLS, a server error or an answer we cannot read.
    Network,
}

/// A failed token call: what it means for the session, and the reason code for diagnostics.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Failed {
    pub kind: AuthError,
    pub reason: Reason,
}

impl Failed {
    fn network(reason: Reason) -> Failed {
        Failed {
            kind: AuthError::Network,
            reason,
        }
    }
}

/// The reason code of a request that got no HTTP answer.
pub fn net_reason(e: &NetError) -> Reason {
    match e {
        NetError::Offline => Reason::Offline,
        NetError::Tls => Reason::Tls,
        NetError::TooLarge => Reason::ExchangeAnswer,
        NetError::Other(_) => Reason::Network,
    }
}

/// The browser address that starts a Google sign-in.
pub fn authorize_path(redirect_to: &str, challenge: &str) -> String {
    format!(
        "/auth/v1/authorize?provider=google&redirect_to={}&code_challenge={}&code_challenge_method=s256",
        pct_encode(redirect_to),
        pct_encode(challenge)
    )
}

#[derive(Deserialize)]
struct TokenAnswer {
    access_token: String,
    refresh_token: String,
    #[serde(default)]
    expires_in: Option<u64>,
    #[serde(default)]
    expires_at: Option<u64>,
    user: UserAnswer,
}

#[derive(Deserialize)]
struct UserAnswer {
    id: String,
    #[serde(default)]
    email: Option<String>,
}

/// Default lifetime when the answer gives none (Supabase's default is one hour).
const DEFAULT_LIFETIME: u64 = 3600;

fn token_call(http: &dyn ApiHttp, req: ApiRequest, now: u64) -> Result<Tokens, Failed> {
    let res = http
        .send(&req)
        .map_err(|e| Failed::network(net_reason(&e)))?;
    tracing::info!(target: "sync", status = %diag::status_class(res.status), "token call answered");
    let kind = match res.status {
        200..=299 => None,
        400 | 401 | 403 | 404 | 422 => Some(AuthError::Refused),
        _ => Some(AuthError::Network),
    };
    if let Some(kind) = kind {
        let reason = Reason::ExchangeHttp(res.status);
        return Err(Failed { kind, reason });
    }
    let answer: TokenAnswer =
        serde_json::from_str(&res.body).map_err(|_| Failed::network(Reason::ExchangeAnswer))?;
    if answer.access_token.is_empty() || answer.refresh_token.is_empty() {
        return Err(Failed::network(Reason::ExchangeAnswer));
    }
    if let (Some(at), Some(lifetime)) = (answer.expires_at, answer.expires_in) {
        diag::clock_check(at.saturating_sub(lifetime), now);
    }
    let expires_at = answer
        .expires_at
        .filter(|at| *at > now)
        .unwrap_or_else(|| now + answer.expires_in.unwrap_or(DEFAULT_LIFETIME));
    Ok(Tokens {
        access_token: Zeroizing::new(answer.access_token),
        refresh_token: Zeroizing::new(answer.refresh_token),
        expires_at,
        user_id: answer.user.id,
        email: answer.user.email.unwrap_or_default(),
    })
}

fn json_body(pairs: &[(&str, &str)]) -> String {
    let map: serde_json::Map<String, serde_json::Value> = pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), serde_json::Value::from(*v)))
        .collect();
    serde_json::Value::Object(map).to_string()
}

/// Trades the auth code from the browser for a session.
pub fn exchange(
    http: &dyn ApiHttp,
    auth_code: &str,
    verifier: &str,
    now: u64,
) -> Result<Tokens, Failed> {
    let body = Zeroizing::new(json_body(&[
        ("auth_code", auth_code),
        ("code_verifier", verifier),
    ]));
    let req = ApiRequest::post("/auth/v1/token?grant_type=pkce", (*body).clone());
    token_call(http, req, now)
}

/// A new session for a refresh token. The old refresh token is spent once this succeeds.
pub fn refresh(http: &dyn ApiHttp, refresh_token: &str, now: u64) -> Result<Tokens, AuthError> {
    let body = Zeroizing::new(json_body(&[("refresh_token", refresh_token)]));
    let req = ApiRequest::post("/auth/v1/token?grant_type=refresh_token", (*body).clone());
    token_call(http, req, now).map_err(|f| f.kind)
}

/// Ends this session on the server (this device only).
pub fn logout(http: &dyn ApiHttp, access_token: &str) -> Result<(), AuthError> {
    let req = ApiRequest::post("/auth/v1/logout?scope=local", "{}".into()).bearer(access_token);
    let res = http.send(&req).map_err(|_| AuthError::Network)?;
    match res.status {
        200..=299 => Ok(()),
        // An already ended session is what we wanted.
        401 | 403 | 404 => Ok(()),
        _ => Err(AuthError::Network),
    }
}

/// Ends every session of the account except this one. Unlike [`logout`], only a 2xx counts:
/// a 401 means the caller's own session was already dead and nothing else was revoked.
pub fn logout_others(http: &dyn ApiHttp, access_token: &str) -> Result<(), AuthError> {
    let req = ApiRequest::post("/auth/v1/logout?scope=others", "{}".into()).bearer(access_token);
    let res = http.send(&req).map_err(|_| AuthError::Network)?;
    match res.status {
        200..=299 => Ok(()),
        _ => Err(AuthError::Network),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cloud::http::{ApiResponse, NetError};
    use std::sync::Mutex;

    struct Canned {
        answer: Result<ApiResponse, NetError>,
        seen: Mutex<Vec<ApiRequest>>,
    }

    impl Canned {
        fn new(status: u16, body: &str) -> Canned {
            Canned {
                answer: Ok(ApiResponse {
                    status,
                    body: body.into(),
                }),
                seen: Mutex::new(Vec::new()),
            }
        }
    }

    impl ApiHttp for Canned {
        fn send(&self, req: &ApiRequest) -> Result<ApiResponse, NetError> {
            self.seen.lock().unwrap().push(req.clone());
            self.answer.clone()
        }
    }

    const OK: &str = r#"{"access_token":"at","token_type":"bearer","expires_in":3600,"refresh_token":"rt","user":{"id":"u1","email":"a@example.com"}}"#;

    #[test]
    fn the_authorize_address_asks_google_with_an_s256_challenge() {
        let p = authorize_path("http://127.0.0.1:5000/auth/callback?state=abc", "ch_1-x");
        assert_eq!(
            p,
            "/auth/v1/authorize?provider=google&redirect_to=http%3A%2F%2F127.0.0.1%3A5000%2Fauth%2Fcallback%3Fstate%3Dabc&code_challenge=ch_1-x&code_challenge_method=s256"
        );
    }

    #[test]
    fn the_exchange_sends_code_and_verifier_and_reads_the_session() {
        let http = Canned::new(200, OK);
        let t = exchange(&http, "code-1", "verifier-1", 1000).unwrap();
        assert_eq!(t.access_token.as_str(), "at");
        assert_eq!(t.refresh_token.as_str(), "rt");
        assert_eq!(t.expires_at, 4600);
        assert_eq!(
            (t.user_id.as_str(), t.email.as_str()),
            ("u1", "a@example.com")
        );
        let seen = http.seen.lock().unwrap();
        assert_eq!(seen[0].path_and_query, "/auth/v1/token?grant_type=pkce");
        let body: serde_json::Value =
            serde_json::from_str(seen[0].body.as_deref().unwrap()).unwrap();
        assert_eq!(body["auth_code"], "code-1");
        assert_eq!(body["code_verifier"], "verifier-1");
        assert!(!format!("{t:?}").contains("rt"));
    }

    #[test]
    fn refresh_uses_the_refresh_grant_and_prefers_expires_at() {
        let http = Canned::new(
            200,
            r#"{"access_token":"a2","refresh_token":"r2","expires_at":9000,"user":{"id":"u"}}"#,
        );
        let t = refresh(&http, "r1", 1000).unwrap();
        assert_eq!((t.expires_at, t.refresh_token.as_str()), (9000, "r2"));
        let seen = http.seen.lock().unwrap();
        assert_eq!(
            seen[0].path_and_query,
            "/auth/v1/token?grant_type=refresh_token"
        );
        assert!(seen[0].body.as_deref().unwrap().contains("\"r1\""));
    }

    #[test]
    fn refusals_and_failures_are_told_apart() {
        for status in [400, 401, 403] {
            assert_eq!(
                refresh(&Canned::new(status, "{}"), "r", 0).unwrap_err(),
                AuthError::Refused
            );
        }
        assert_eq!(
            refresh(&Canned::new(500, "{}"), "r", 0).unwrap_err(),
            AuthError::Network
        );
        assert_eq!(
            refresh(&Canned::new(200, "not json"), "r", 0).unwrap_err(),
            AuthError::Network
        );
        let offline = Canned {
            answer: Err(NetError::Offline),
            seen: Mutex::new(Vec::new()),
        };
        assert_eq!(refresh(&offline, "r", 0).unwrap_err(), AuthError::Network);
    }

    #[test]
    fn logout_sends_the_access_token_and_accepts_an_ended_session() {
        let http = Canned::new(204, "");
        logout(&http, "at").unwrap();
        let seen = http.seen.lock().unwrap();
        assert_eq!(seen[0].path_and_query, "/auth/v1/logout?scope=local");
        assert_eq!(seen[0].header("Authorization"), Some("Bearer at"));
        drop(seen);
        logout(&Canned::new(401, ""), "at").unwrap();
        assert_eq!(
            logout(&Canned::new(503, ""), "at").unwrap_err(),
            AuthError::Network
        );
    }

    #[test]
    fn logout_others_needs_a_2xx_answer() {
        let http = Canned::new(204, "");
        logout_others(&http, "at").unwrap();
        let seen = http.seen.lock().unwrap();
        assert_eq!(seen[0].path_and_query, "/auth/v1/logout?scope=others");
        assert_eq!(seen[0].header("Authorization"), Some("Bearer at"));
        drop(seen);
        // A dead caller session revoked nothing, so it must not read as success.
        for status in [401, 403, 404, 503] {
            assert_eq!(
                logout_others(&Canned::new(status, ""), "at").unwrap_err(),
                AuthError::Network
            );
        }
    }
}
