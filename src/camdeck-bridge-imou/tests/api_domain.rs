//! The Imou API host allow-list: the bridge sends the accessToken and signed calls only
//! to an https Imou host, whether the domain comes from the cloud's token reply or from
//! stored credentials.

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test code")]

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::AtomicU32;

use camdeck_bridge::proto::codes;
use camdeck_bridge::proto::methods::SecretValue;
use camdeck_bridge_imou::api::client::{HttpApi, install_crypto_provider};
use camdeck_bridge_imou::api::fake::FakeApi;
use camdeck_bridge_imou::api::{ApiError, BoxFut, CloudApi, Session, account_id_for};
use camdeck_bridge_imou::session::Accounts;
use camdeck_bridge_sdk::Notify;
use secrecy::SecretString;
use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const FOREIGN: [&str; 8] = [
    "http://openapi.easy4ip.com",
    "https://127.0.0.1",
    "https://[::1]",
    "https://evil.example",
    "https://openapi.easy4ip.com.evil.com",
    "https://user@openapi.easy4ip.com",
    "https://openapi.easy4ip.com:8443",
    "https://openapi.easy4ip.com./",
];

fn session(api_domain: &str) -> Session {
    Session {
        account_id: "imo-test".into(),
        app_id: "test-app-id".into(),
        app_secret: SecretString::from("test-app-secret"),
        access_token: SecretString::from("test-access-token"),
        token_expires_at: i64::MAX,
        api_domain: api_domain.into(),
        daily_token_requests: Arc::new(AtomicU32::new(0)),
        daily_token_reset_date: Arc::new(std::sync::Mutex::new(String::new())),
    }
}

fn credentials(api_domain: &str) -> BTreeMap<String, SecretValue> {
    let mut c = session(api_domain).to_credentials();
    c.insert(
        "apiDomain".into(),
        SecretValue {
            secret: api_domain.into(),
        },
    );
    c
}

fn assert_refused(err: &ApiError, domain: &str) {
    assert!(
        matches!(err, ApiError::ForeignApiDomain),
        "{domain}: {err:?}"
    );
    assert_eq!(err.rpc_code(), codes::VENDOR);
    let text = err.to_string();
    assert!(
        !text.contains("evil") && !text.contains("127.0.0.1"),
        "{text}"
    );
    assert!(!text.contains("test-access-token"), "{text}");
}

#[tokio::test]
async fn a_cloud_call_to_a_foreign_session_domain_is_refused_before_sending() {
    install_crypto_provider();
    let api = HttpApi::new().unwrap();
    for domain in FOREIGN {
        let err = api.devices(&session(domain)).await.unwrap_err();
        assert_refused(&err, domain);
    }
}

#[test]
fn stored_credentials_with_a_foreign_domain_are_refused() {
    for domain in FOREIGN {
        let err = Session::from_credentials(&credentials(domain)).unwrap_err();
        assert_refused(&err, domain);
    }
}

#[test]
fn stored_imou_domains_load_in_canonical_form() {
    for (stored, canonical) in [
        ("https://openapi.easy4ip.com", "https://openapi.easy4ip.com"),
        (
            "HTTPS://OpenAPI-SG.Easy4IP.com/",
            "https://openapi-sg.easy4ip.com",
        ),
        (
            "https://openapi-fk.easy4ip.com:443",
            "https://openapi-fk.easy4ip.com",
        ),
        ("https://openapi.lechange.cn", "https://openapi.lechange.cn"),
        ("", "https://openapi.easy4ip.com"),
    ] {
        let s = Session::from_credentials(&credentials(stored)).unwrap();
        assert_eq!(s.api_domain, canonical, "{stored}");
    }
}

async fn token_server(current_domain: &str) -> MockServer {
    let server = MockServer::start().await;
    let resp = json!({
        "result": {
            "code": "0",
            "msg": "success",
            "data": {
                "accessToken": "test-token",
                "expireTime": 604800,
                "currentDomain": current_domain
            }
        },
        "id": "1"
    });
    Mock::given(method("POST"))
        .and(path("/openapi/accessToken"))
        .respond_with(ResponseTemplate::new(200).set_body_json(resp))
        .mount(&server)
        .await;
    server
}

#[tokio::test]
async fn sign_in_fails_when_the_cloud_names_a_foreign_domain() {
    install_crypto_provider();
    for domain in FOREIGN {
        let server = token_server(domain).await;
        let api = HttpApi::with_base_url(&server.uri()).unwrap();
        let err = api
            .login("test-app-id", &SecretString::from("test-secret"))
            .await
            .unwrap_err();
        assert_refused(&err, domain);
        let err = api
            .refresh_token(&session("https://openapi.easy4ip.com"))
            .await
            .unwrap_err();
        assert_refused(&err, domain);
    }
}

#[tokio::test]
async fn sign_in_keeps_an_imou_domain_from_the_cloud() {
    install_crypto_provider();
    let server = token_server("https://OpenAPI-SG.easy4ip.com").await;
    let api = HttpApi::with_base_url(&server.uri()).unwrap();
    let s = api
        .login("test-app-id", &SecretString::from("test-secret"))
        .await
        .unwrap();
    assert_eq!(s.api_domain, "https://openapi-sg.easy4ip.com");
}

#[derive(Default)]
struct Recorder(std::sync::Mutex<Vec<Value>>);

impl Notify for Recorder {
    fn notify<'a>(&'a self, _method: &'static str, params: Value) -> BoxFut<'a, ()> {
        self.0.lock().unwrap().push(params);
        Box::pin(async {})
    }
}

/// A synced or tampered account whose domain is foreign never reaches the cloud: the
/// account asks for a new sign-in and the state text names neither domain nor token.
#[tokio::test]
async fn a_synced_account_with_a_foreign_domain_makes_no_cloud_call() {
    let api = Arc::new(FakeApi::standard());
    let recorder = Arc::new(Recorder::default());
    let accounts = Accounts::new(api.clone(), recorder.clone());
    let account_id = account_id_for("test-app-id");
    accounts
        .connect(&account_id, &credentials("https://evil.example"))
        .await;

    assert_eq!(api.devices_calls(), 0);
    let states = recorder.0.lock().unwrap();
    let state = states.last().expect("an account state");
    assert_eq!(state["state"], "BAD_CREDENTIALS", "{state}");
    let text = state.to_string();
    assert!(
        !text.contains("evil") && !text.contains("test-access-token"),
        "{text}"
    );
}

/// A refresh reply that names a foreign domain asks for a new sign-in instead of being
/// retried as a passing outage.
#[tokio::test]
async fn a_refresh_to_a_foreign_domain_asks_for_a_new_sign_in() {
    install_crypto_provider();
    let server = token_server("https://evil.example").await;
    Mock::given(method("POST"))
        .and(path("/openapi/listDeviceDetailsByPage"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "result": { "code": "TK1002", "msg": "token expired" }
        })))
        .mount(&server)
        .await;
    let api = Arc::new(HttpApi::with_base_url(&server.uri()).unwrap());
    let recorder = Arc::new(Recorder::default());
    let accounts = Accounts::new(api, recorder.clone());
    accounts
        .connect(
            &account_id_for("test-app-id"),
            &credentials("https://openapi.easy4ip.com"),
        )
        .await;

    let states = recorder.0.lock().unwrap();
    let state = states.last().expect("an account state");
    assert_eq!(state["state"], "BAD_CREDENTIALS", "{state}");
}
