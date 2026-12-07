//! The storage reply logs the integer state codes of each card (`status`, `hdStatus`,
//! `type`, `healthLevel`) so the live log can settle what they mean. The log capture is
//! process-global, so this file holds one test.

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test code")]
use camdeck_bridge_ezviz::api::http::{HttpApi, install_crypto_provider};
use camdeck_bridge_ezviz::api::{CloudApi, Session};
use camdeck_bridge_ezviz::log::{start_capture, take_captured};
use secrecy::SecretString;
use serde_json::Value;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const NESTED: &str = include_str!("../fixtures/storage-nested-masked.json");

fn session() -> Session {
    Session {
        session_id: SecretString::from("FAKE-SESSION-ID-aaa".to_string()),
        refresh_session_id: SecretString::from("FAKE-REFRESH-ID-bbb".to_string()),
        api_domain: "apitest.ezvizlife.com".to_string(),
        feature_code: "fake-feature-code-0001".to_string(),
    }
}

#[tokio::test]
async fn storage_logs_the_integer_state_codes_of_each_card() {
    start_capture();
    install_crypto_provider();
    let server = MockServer::start().await;
    let mut body: Value = serde_json::from_str(NESTED).unwrap();
    let card = &mut body["storageStatus"]["storageList"][0];
    card["status"] = 0.into();
    card["hdStatus"] = 1.into();
    card["type"] = 2.into();
    card["healthLevel"] = 3.into();
    Mock::given(method("POST"))
        .and(path("/api/device/queryStorageStatus"))
        .respond_with(ResponseTemplate::new(200).set_body_json(body))
        .mount(&server)
        .await;
    let api = HttpApi::with_base_url(&server.uri()).unwrap();
    api.storage(&session(), "FAKE0001").await.unwrap();
    let parsed: Vec<Value> = take_captured()
        .iter()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let codes = parsed
        .iter()
        .find(|line| line["msg"] == "storage cards")
        .expect("the card codes are logged");
    let card = &codes["fields"]["cards"][0];
    assert_eq!(card["status"], 0);
    assert_eq!(card["hdStatus"], 1);
    assert_eq!(card["type"], 2);
    assert_eq!(card["healthLevel"], 3);
    let line = codes.to_string();
    assert!(
        !line.contains("capacity") && !line.contains("firstRecordTime"),
        "{line}"
    );
}
