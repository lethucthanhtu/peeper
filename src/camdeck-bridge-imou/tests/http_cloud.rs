//! Wiremock tests for the Imou cloud recording list (`queryCloudRecords`). Fake
//! credentials and fake serials only; nothing here contacts an Imou host.

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test code")]

use std::sync::Arc;
use std::sync::atomic::AtomicU32;

use camdeck_bridge_imou::api::client::{HttpApi, install_crypto_provider};
use camdeck_bridge_imou::api::{ApiError, CloudApi, CloudRecord, Session};
use secrecy::SecretString;
use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const SERIAL: &str = "FAKEIMOU0001";
const ROUTE: &str = "/openapi/queryCloudRecords";
/// 2025-01-01T00:00:00Z and one hour later.
const BEGIN: i64 = 1_735_689_600;
const END: i64 = 1_735_693_200;

fn session(base_url: &str) -> Session {
    Session {
        account_id: "imo-test".into(),
        app_id: "test-app-id".into(),
        app_secret: SecretString::from("test-app-secret"),
        access_token: SecretString::from("test-access-token"),
        token_expires_at: 1_735_000_000,
        api_domain: base_url.to_string(),
        daily_token_requests: Arc::new(AtomicU32::new(0)),
        daily_token_reset_date: Arc::new(std::sync::Mutex::new("2026-11-25".into())),
    }
}

async fn start() -> (MockServer, HttpApi) {
    install_crypto_provider();
    let server = MockServer::start().await;
    let api = HttpApi::with_base_url(&server.uri()).unwrap();
    (server, api)
}

async fn answer(server: &MockServer, code: &str, data: Value) {
    Mock::given(method("POST"))
        .and(path(ROUTE))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "result": {"code": code, "msg": "fake", "data": data}
        })))
        .mount(server)
        .await;
}

async fn list(server: &MockServer, api: &HttpApi) -> Result<Vec<CloudRecord>, ApiError> {
    api.cloud_records(&session(&server.uri()), SERIAL, BEGIN, END)
        .await
}

#[tokio::test]
async fn the_request_names_the_camera_and_a_widened_range() {
    let (server, api) = start().await;
    answer(&server, "0", json!({"records": []})).await;
    list(&server, &api).await.unwrap();
    let reqs = server.received_requests().await.unwrap();
    assert_eq!(reqs.len(), 1);
    let body: Value = serde_json::from_slice(&reqs[0].body).unwrap();
    let p = &body["params"];
    assert_eq!(p["token"], "test-access-token");
    assert_eq!(p["deviceId"], SERIAL);
    assert_eq!(p["channelId"], "0");
    // 14 hours of slack each side covers a camera that keeps local time.
    assert_eq!(p["beginTime"], "2024-12-31 10:00:00");
    assert_eq!(p["endTime"], "2025-01-01 15:00:00");
    assert_eq!(p["queryRange"], "1-100");
}

#[tokio::test]
async fn records_are_parsed_and_sorted() {
    let (server, api) = start().await;
    answer(
        &server,
        "0",
        json!({"records": [
            {"recordId": "2", "beginTime": "2025-01-01 00:40:00", "endTime": "2025-01-01 00:41:00",
             "size": "1024", "type": "0"},
            {"recordId": "1", "beginTime": "2025-01-01 00:10:00", "endTime": "2025-01-01 00:10:30"}
        ]}),
    )
    .await;
    assert_eq!(
        list(&server, &api).await.unwrap(),
        vec![
            CloudRecord {
                start_unix: 1_735_690_200,
                stop_unix: 1_735_690_230
            },
            CloudRecord {
                start_unix: 1_735_692_000,
                stop_unix: 1_735_692_060
            },
        ]
    );
}

#[tokio::test]
async fn no_cloud_plan_means_no_records() {
    for data in [json!({"records": []}), json!({}), json!(null)] {
        let (server, api) = start().await;
        answer(&server, "0", data.clone()).await;
        assert!(list(&server, &api).await.unwrap().is_empty(), "{data}");
    }
}

#[tokio::test]
async fn offline_and_vendor_errors_map() {
    let (server, api) = start().await;
    answer(&server, "DV1007", json!({})).await;
    let err = list(&server, &api).await.unwrap_err();
    assert!(matches!(err, ApiError::DeviceOffline), "{err:?}");

    let (server, api) = start().await;
    answer(&server, "OP1011", json!({})).await;
    let err = list(&server, &api).await.unwrap_err();
    assert!(!matches!(err, ApiError::DeviceOffline), "{err:?}");
}

#[tokio::test]
async fn a_bad_serial_is_refused_before_any_request() {
    let (server, api) = start().await;
    answer(&server, "0", json!({"records": []})).await;
    assert!(
        api.cloud_records(&session(&server.uri()), "../FAKE", BEGIN, END)
            .await
            .is_err()
    );
    assert!(server.received_requests().await.unwrap().is_empty());
}
