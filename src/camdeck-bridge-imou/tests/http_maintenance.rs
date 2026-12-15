//! Wiremock tests for the Imou maintenance calls (restart, SD card state and sizes,
//! breathing light). Fake credentials and fake serials only; nothing here contacts an
//! Imou host and no camera is restarted.

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test code")]

use std::sync::Arc;
use std::sync::atomic::AtomicU32;

use camdeck_bridge::proto::methods::{SecretValue, SettingKey, SettingValue, StorageState};
use camdeck_bridge_imou::api::client::{HttpApi, install_crypto_provider};
use camdeck_bridge_imou::api::{ApiError, BoxFut, CloudApi, Session};
use camdeck_bridge_imou::session::Accounts;
use camdeck_bridge_sdk::Notify;
use secrecy::SecretString;
use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const SERIAL: &str = "FAKEIMOU0001";
const SD_FIXTURE: &str = include_str!("../fixtures/sdcard-status-masked.json");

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

async fn answer(server: &MockServer, route: &str, code: &str, data: Value) {
    Mock::given(method("POST"))
        .and(path(format!("/openapi/{route}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "result": {"code": code, "msg": "fake", "data": data}
        })))
        .mount(server)
        .await;
}

/// The `params` of the one request the server got for `route`. Looked up by path, not by
/// position, so a stray or reordered request cannot shift the answer.
async fn params(server: &MockServer, route: &str) -> Value {
    let want = format!("/openapi/{route}");
    let reqs = server.received_requests().await.unwrap();
    let mut hits = reqs.iter().filter(|r| r.url.path() == want);
    let req = hits
        .next()
        .unwrap_or_else(|| panic!("no request for {route}"));
    assert!(hits.next().is_none(), "more than one request for {route}");
    let body: Value = serde_json::from_slice(&req.body).unwrap();
    body["params"].clone()
}

#[tokio::test]
async fn restart_device_sends_token_and_device_id() {
    let (server, api) = start().await;
    answer(&server, "restartDevice", "0", json!({})).await;
    api.reboot(&session(&server.uri()), SERIAL).await.unwrap();
    let p = params(&server, "restartDevice").await;
    assert_eq!(p["deviceId"], SERIAL);
    assert_eq!(p["token"], "test-access-token");
}

#[tokio::test]
async fn restart_maps_offline_and_vendor_errors() {
    let (server, api) = start().await;
    answer(&server, "restartDevice", "DV1007", json!({})).await;
    let err = api
        .reboot(&session(&server.uri()), SERIAL)
        .await
        .unwrap_err();
    assert!(matches!(err, ApiError::DeviceOffline), "{err:?}");

    let (server, api) = start().await;
    answer(&server, "restartDevice", "OP1011", json!({})).await;
    let err = api
        .reboot(&session(&server.uri()), SERIAL)
        .await
        .unwrap_err();
    assert!(!matches!(err, ApiError::DeviceOffline), "{err:?}");
}

#[tokio::test]
async fn an_unreachable_cloud_fails_the_restart() {
    // A listener that closes every connection at once: the call fails with no server behind
    // it. (A released port is not safe: another test process can bind it and receive this
    // request, which then lands in that test's request log.)
    install_crypto_provider();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let closer = tokio::spawn(async move {
        while let Ok((conn, _)) = listener.accept().await {
            drop(conn);
        }
    });
    let api = HttpApi::with_base_url(&base).unwrap();
    assert!(api.reboot(&session(&base), SERIAL).await.is_err());
    closer.abort();
}

#[tokio::test]
async fn a_normal_card_reads_its_sizes() {
    let (server, api) = start().await;
    answer(
        &server,
        "deviceSdcardStatus",
        "0",
        json!({"status": "normal"}),
    )
    .await;
    answer(
        &server,
        "deviceStorage",
        "0",
        json!({"totalBytes": 31_254_904_832_u64, "usedBytes": 27_553_759_232_u64}),
    )
    .await;
    let cards = api.storage(&session(&server.uri()), SERIAL).await.unwrap();
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0].state, StorageState::Normal);
    assert_eq!(cards[0].total_bytes, Some(31_254_904_832));
    assert_eq!(cards[0].free_bytes, Some(3_701_145_600));
    let status = params(&server, "deviceSdcardStatus").await;
    assert_eq!(status["deviceId"], SERIAL);
    assert_eq!(params(&server, "deviceStorage").await["deviceId"], SERIAL);
}

#[tokio::test]
async fn no_card_and_a_bad_card_skip_the_size_call() {
    for (status, want) in [
        ("empty", StorageState::Absent),
        ("abnormal", StorageState::Error),
    ] {
        let (server, api) = start().await;
        answer(
            &server,
            "deviceSdcardStatus",
            "0",
            json!({"status": status}),
        )
        .await;
        let cards = api.storage(&session(&server.uri()), SERIAL).await.unwrap();
        assert_eq!(cards[0].state, want, "{status}");
        assert_eq!(cards[0].total_bytes, None);
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
    }
}

#[tokio::test]
async fn storage_of_an_offline_camera_is_offline() {
    let (server, api) = start().await;
    answer(&server, "deviceSdcardStatus", "DV1007", json!({})).await;
    let err = api
        .storage(&session(&server.uri()), SERIAL)
        .await
        .unwrap_err();
    assert!(matches!(err, ApiError::DeviceOffline), "{err:?}");
}

#[tokio::test]
async fn breathing_light_reads_and_writes_on_off() {
    let (server, api) = start().await;
    answer(
        &server,
        "getDeviceCameraStatus",
        "0",
        json!({"status": "on"}),
    )
    .await;
    answer(&server, "modifyBreathingLight", "0", json!({})).await;
    let s = session(&server.uri());
    let cur = api
        .get_setting(&s, SERIAL, SettingKey::StatusLed)
        .await
        .unwrap();
    assert_eq!(cur, SettingValue::Switch(true));
    assert_eq!(
        params(&server, "getDeviceCameraStatus").await["enableType"],
        "breathingLight"
    );
    let set = api
        .set_setting(
            &s,
            SERIAL,
            SettingKey::StatusLed,
            &SettingValue::Switch(false),
        )
        .await
        .unwrap();
    assert_eq!(set, SettingValue::Switch(false));
    assert_eq!(
        params(&server, "modifyBreathingLight").await["status"],
        "off"
    );
}

#[derive(Default)]
struct Recorder(std::sync::Mutex<Vec<(String, Value)>>);

impl Notify for Recorder {
    fn notify<'a>(&'a self, method: &'static str, params: Value) -> BoxFut<'a, ()> {
        self.0.lock().unwrap().push((method.to_string(), params));
        Box::pin(async {})
    }
}

fn variant(name: &str) -> Value {
    let fixture: Value = serde_json::from_str(SD_FIXTURE).unwrap();
    fixture["variants"][name].clone()
}

async fn mount_sd_status(server: &MockServer, name: &str) {
    Mock::given(method("POST"))
        .and(path("/openapi/deviceSdcardStatus"))
        .respond_with(ResponseTemplate::new(200).set_body_json(variant(name)))
        .mount(server)
        .await;
}

async fn connected_accounts(server: &MockServer) -> (Arc<Accounts>, Arc<Recorder>) {
    answer(
        server,
        "listDeviceDetailsByPage",
        "0",
        json!({
            "count": 1,
            "deviceList": [{
                "deviceId": SERIAL,
                "deviceName": "Fake Cam",
                "deviceModel": "FAKE-MODEL",
                "deviceVersion": "V1",
                "status": "online",
                "deviceAbility": "LocalStorage,CloudStorage",
                "channels": [{
                    "channelId": "0",
                    "channelName": "Fake Cam",
                    "status": "online",
                    "channelAbility": ""
                }]
            }]
        }),
    )
    .await;
    answer(
        server,
        "deviceStorage",
        "0",
        json!({"totalBytes": 100, "usedBytes": 40}),
    )
    .await;
    let recorder = Arc::new(Recorder::default());
    let api = Arc::new(HttpApi::with_base_url(&server.uri()).unwrap());
    let accounts = Accounts::new(api, recorder.clone());
    let credentials: std::collections::BTreeMap<String, SecretValue> = [
        ("appId", "test-app-id"),
        ("appSecret", "test-app-secret"),
        ("accessToken", "test-access-token"),
        ("apiDomain", "https://openapi.easy4ip.com"),
        ("tokenExpiresAt", "4102444800"),
    ]
    .into_iter()
    .map(|(key, value)| {
        (
            key.to_string(),
            SecretValue {
                secret: value.to_string(),
            },
        )
    })
    .collect();
    let account_id = camdeck_bridge_imou::api::account_id_for("test-app-id");
    accounts.connect(&account_id, &credentials).await;
    (accounts, recorder)
}

async fn wire_sd_card(accounts: &Accounts) -> Option<bool> {
    let device = accounts.device(&format!("imou:{SERIAL}")).await.unwrap();
    let playback = device.capabilities.playback.unwrap();
    assert!(playback.sd, "sd stays true");
    playback.sd_card
}

fn device_changes(recorder: &Recorder) -> usize {
    recorder
        .0
        .lock()
        .unwrap()
        .iter()
        .filter(|(name, _)| name == "devices.changed")
        .count()
}

#[tokio::test]
async fn playback_sd_false_when_card_empty() {
    let (server, _api) = start().await;
    mount_sd_status(&server, "empty").await;
    let (accounts, recorder) = connected_accounts(&server).await;
    assert_eq!(wire_sd_card(&accounts).await, None);
    let before = device_changes(&recorder);

    let cards = accounts.storage(SERIAL).await.unwrap();
    assert_eq!(cards[0].state, StorageState::Absent);
    assert_eq!(wire_sd_card(&accounts).await, Some(false));
    assert_eq!(device_changes(&recorder), before + 1);

    accounts.storage(SERIAL).await.unwrap();
    assert_eq!(device_changes(&recorder), before + 1, "unchanged: no delta");
}

#[tokio::test]
async fn playback_sd_true_for_normal_recovering_and_abnormal_cards() {
    for name in ["normal", "recovering", "abnormal"] {
        let (server, _api) = start().await;
        mount_sd_status(&server, name).await;
        let (accounts, _recorder) = connected_accounts(&server).await;
        accounts.storage(SERIAL).await.unwrap();
        assert_eq!(wire_sd_card(&accounts).await, Some(true), "{name}");
    }
}

#[tokio::test]
async fn playback_sd_card_unknown_when_status_is_unreadable() {
    let (server, _api) = start().await;
    mount_sd_status(&server, "unreadable").await;
    let (accounts, _recorder) = connected_accounts(&server).await;
    let err = accounts.storage(SERIAL).await.unwrap_err();
    assert!(matches!(err, ApiError::Protocol(_)), "{err:?}");
    assert_eq!(wire_sd_card(&accounts).await, None);
}

#[tokio::test]
async fn an_unreadable_status_clears_a_known_card_state() {
    let (server, _api) = start().await;
    mount_sd_status(&server, "empty").await;
    let (accounts, _recorder) = connected_accounts(&server).await;
    accounts.storage(SERIAL).await.unwrap();
    assert_eq!(wire_sd_card(&accounts).await, Some(false));
    server.reset().await;
    mount_sd_status(&server, "unreadable").await;
    accounts.storage(SERIAL).await.unwrap_err();
    assert_eq!(wire_sd_card(&accounts).await, None);
}

#[tokio::test]
async fn a_cloud_error_keeps_the_last_known_card_state() {
    let (server, _api) = start().await;
    mount_sd_status(&server, "empty").await;
    let (accounts, _recorder) = connected_accounts(&server).await;
    accounts.storage(SERIAL).await.unwrap();
    server.reset().await;
    answer(&server, "deviceSdcardStatus", "DV1007", json!({})).await;
    accounts.storage(SERIAL).await.unwrap_err();
    assert_eq!(wire_sd_card(&accounts).await, Some(false));
}
