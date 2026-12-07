//! Maintenance calls of `HttpApi` (reboot, storage status, Wi-Fi signal) against a
//! wiremock server. Fake credentials and fake serials only; nothing here contacts an
//! EZVIZ host and no camera is restarted.

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test code")]
use camdeck_bridge_ezviz::api::http::{HttpApi, install_crypto_provider};
use camdeck_bridge_ezviz::api::{ApiError, CloudApi, CloudStorageState, Session};
use camdeck_bridge_ezviz::log::{start_capture, take_captured};
use secrecy::SecretString;
use serde_json::{Value, json};
use wiremock::matchers::{body_string_contains, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const FEATURE: &str = "fake-feature-code-0001";
const SESSION_ID: &str = "FAKE-SESSION-ID-aaa";
const SYS_OPER: &str = "/api/device/v2/sysOper/FAKE0001";
const STORAGE: &str = "/api/device/queryStorageStatus";
const MIB: u64 = 1024 * 1024;
const STORAGE_FIXTURE: &str = include_str!("../fixtures/storage-status-masked.json");
const STORAGE_NESTED_FIXTURE: &str = include_str!("../fixtures/storage-nested-masked.json");

fn session() -> Session {
    Session {
        session_id: SecretString::from(SESSION_ID.to_string()),
        refresh_session_id: SecretString::from("FAKE-REFRESH-ID-bbb".to_string()),
        api_domain: "apitest.ezvizlife.com".to_string(),
        feature_code: FEATURE.to_string(),
    }
}

fn api(server: &MockServer) -> HttpApi {
    install_crypto_provider();
    HttpApi::with_base_url(&server.uri()).unwrap()
}

fn reply(body: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(body)
}

async fn answer(server: &MockServer, verb: &str, route: &str, body: Value) {
    Mock::given(method(verb))
        .and(path(route))
        .respond_with(reply(body))
        .mount(server)
        .await;
}

#[tokio::test]
async fn reboot_posts_sys_oper_with_the_restart_code() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SYS_OPER))
        .and(header("sessionId", SESSION_ID))
        .and(body_string_contains("oper=1"))
        .and(body_string_contains("deviceSerial=FAKE0001"))
        .and(body_string_contains("delay=1"))
        .respond_with(reply(json!({"meta": {"code": 200}})))
        .expect(1)
        .mount(&server)
        .await;
    api(&server).reboot(&session(), "FAKE0001").await.unwrap();
}

#[tokio::test]
async fn reboot_maps_offline_expired_and_vendor_errors() {
    for (body, want) in [
        (json!({"meta": {"code": 2009}}), "offline"),
        (json!({"meta": {"code": 401}}), "expired"),
        (json!({"resultCode": "-1"}), "vendor"),
    ] {
        let server = MockServer::start().await;
        answer(&server, "POST", SYS_OPER, body).await;
        let err = api(&server)
            .reboot(&session(), "FAKE0001")
            .await
            .unwrap_err();
        let ok = match want {
            "offline" => matches!(err, ApiError::DeviceOffline),
            "expired" => matches!(err, ApiError::SessionExpired),
            _ => matches!(err, ApiError::Vendor { .. }),
        };
        assert!(ok, "{want}: {err:?}");
    }
}

#[tokio::test]
async fn reboot_rejects_a_bad_serial_before_any_request() {
    let server = MockServer::start().await;
    let err = api(&server)
        .reboot(&session(), "../FAKE0001")
        .await
        .unwrap_err();
    assert!(!matches!(err, ApiError::DeviceOffline), "{err:?}");
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn an_unreachable_cloud_is_offline() {
    // A port that was bound and released: nothing listens there. (A dropped wiremock
    // server goes back to a shared pool and may answer for another test.)
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    install_crypto_provider();
    let api = HttpApi::with_base_url(&format!("http://127.0.0.1:{port}")).unwrap();
    let err = api.reboot(&session(), "FAKE0001").await.unwrap_err();
    assert!(
        matches!(err, ApiError::Offline(_) | ApiError::Timeout),
        "{err:?}"
    );
}

#[tokio::test]
async fn storage_sends_the_sub_serial_and_reads_cards() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(STORAGE))
        .and(header("sessionId", SESSION_ID))
        .and(body_string_contains("subSerial=FAKE0001"))
        .respond_with(reply(json!({
            "resultCode": "0",
            "storageStatus": [
                {"index": 0, "name": "SD card", "status": 0, "capacity": 29_808, "freeSpace": 3_530},
                {"index": 1, "status": "2"}
            ]
        })))
        .expect(1)
        .mount(&server)
        .await;
    let cards = api(&server).storage(&session(), "FAKE0001").await.unwrap();
    assert_eq!(cards.len(), 2);
    assert_eq!(cards[0].state, CloudStorageState::Normal);
    assert_eq!(cards[0].name.as_deref(), Some("SD card"));
    assert_eq!(cards[0].total_bytes, Some(29_808 * MIB));
    assert_eq!(cards[0].free_bytes, Some(3_530 * MIB));
    assert_eq!(cards[1].state, CloudStorageState::Unformatted);
    assert_eq!(cards[1].index, 1);
    assert_eq!(cards[1].total_bytes, None);
}

#[tokio::test]
async fn storage_without_a_card_is_an_empty_list() {
    let server = MockServer::start().await;
    answer(
        &server,
        "POST",
        STORAGE,
        json!({"resultCode": "0", "storageStatus": []}),
    )
    .await;
    let cards = api(&server).storage(&session(), "FAKE0001").await.unwrap();
    assert!(cards.is_empty());
}

#[tokio::test]
async fn storage_string_encoded_list_reads_cards() {
    let server = MockServer::start().await;
    let body: Value = serde_json::from_str(STORAGE_FIXTURE).unwrap();
    assert!(body["storageStatus"].is_string());
    answer(&server, "POST", STORAGE, body).await;
    let cards = api(&server).storage(&session(), "FAKE0001").await.unwrap();
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0].index, 1);
    assert_eq!(cards[0].state, CloudStorageState::Normal);
    assert_eq!(cards[0].total_bytes, Some(29_808 * MIB));
    assert_eq!(cards[0].free_bytes, Some(3_530 * MIB));
}

#[tokio::test]
async fn storage_nested_storage_list_reads_cards() {
    let server = MockServer::start().await;
    let body: Value = serde_json::from_str(STORAGE_NESTED_FIXTURE).unwrap();
    assert!(body["storageStatus"].is_object());
    answer(&server, "POST", STORAGE, body).await;
    let cards = api(&server).storage(&session(), "FAKE0001").await.unwrap();
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0].index, 1);
    assert_eq!(cards[0].state, CloudStorageState::Normal);
    assert_eq!(cards[0].total_bytes, Some(29_808 * MIB));
}

#[tokio::test]
async fn storage_unknown_shape_logs_keys_only() {
    const VALUE: &str = "SENTINEL-VALUE-c41d";
    const OTHER_SESSION: &str = "SENTINEL-SESSION-ID-zzz";
    start_capture();
    let server = MockServer::start().await;
    answer(
        &server,
        "POST",
        STORAGE,
        json!({"resultCode": "0", "storageStatus": 7, "note": VALUE, "info": {"unit": VALUE}}),
    )
    .await;
    let mut other = session();
    other.session_id = SecretString::from(OTHER_SESSION.to_string());
    let err = api(&server).storage(&other, "FAKE0001").await.unwrap_err();
    assert!(matches!(err, ApiError::Protocol(_)), "{err:?}");

    let parsed: Vec<Value> = take_captured()
        .iter()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let text = parsed
        .iter()
        .map(|line| {
            let mut line = line.clone();
            line.as_object_mut().unwrap().remove("ts");
            line.to_string()
        })
        .collect::<Vec<_>>()
        .join("\n");
    for secret in [VALUE, OTHER_SESSION, "127.0.0.1"] {
        assert!(!text.contains(secret), "{secret} leaked: {text}");
    }
    let logged = parsed
        .iter()
        .find(|line| {
            line["msg"] == "storage reply"
                && line["fields"]["shape"]
                    .as_str()
                    .is_some_and(|shape| shape.contains("note:string"))
        })
        .expect("the storage reply shape is logged");
    assert_eq!(logged["level"], "info");
    let shape = logged["fields"]["shape"].as_str().unwrap();
    assert!(shape.contains("storageStatus:int"), "{shape}");
    assert!(shape.contains("info:{unit:string}"), "{shape}");
    assert!(shape.contains("resultCode:string"), "{shape}");
}

#[tokio::test]
async fn storage_maps_offline_and_vendor_errors() {
    let server = MockServer::start().await;
    answer(&server, "POST", STORAGE, json!({"resultCode": "2009"})).await;
    let err = api(&server)
        .storage(&session(), "FAKE0001")
        .await
        .unwrap_err();
    assert!(matches!(err, ApiError::DeviceOffline), "{err:?}");

    let server = MockServer::start().await;
    answer(&server, "POST", STORAGE, json!({"resultCode": "-6"})).await;
    let err = api(&server)
        .storage(&session(), "FAKE0001")
        .await
        .unwrap_err();
    assert!(matches!(err, ApiError::Vendor { .. }), "{err:?}");
}

#[tokio::test]
async fn devices_read_the_wifi_signal_clamped_to_percent() {
    let server = MockServer::start().await;
    answer(
        &server,
        "GET",
        "/v3/userdevices/v1/resources/pagelist",
        json!({
            "meta": {"code": 200},
            "page": {"hasNext": false},
            "deviceInfos": [
                {"deviceSerial": "FAKE0001", "status": 1},
                {"deviceSerial": "FAKE0002", "status": 1},
                {"deviceSerial": "FAKE0003", "status": 1}
            ],
            "WIFI": {"FAKE0001": {"signal": 78}, "FAKE0002": {"signal": "140"}}
        }),
    )
    .await;
    let devices = api(&server).devices(&session()).await.unwrap();
    assert_eq!(devices[0].wifi_signal, Some(78));
    assert_eq!(devices[1].wifi_signal, Some(100));
    assert_eq!(devices[2].wifi_signal, None);
}
