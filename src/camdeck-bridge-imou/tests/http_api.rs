//! Wiremock tests for the Imou Open Platform API client.

use std::sync::Arc;
use std::sync::atomic::AtomicU32;

use camdeck_bridge::proto::methods::{SettingKey, SettingValue};
use camdeck_bridge_imou::api::client::{HttpApi, install_crypto_provider};
use camdeck_bridge_imou::api::{ApiError, CloudApi, Session};
use secrecy::SecretString;
use serde_json::json;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn setup() {
    install_crypto_provider();
}

fn test_session(base_url: &str) -> Session {
    Session {
        account_id: "imo-test".into(),
        app_id: "test-app-id".into(),
        app_secret: SecretString::from("test-app-secret"),
        access_token: SecretString::from("test-access-token"),
        token_expires_at: 1735000000,
        api_domain: base_url.to_string(),
        daily_token_requests: Arc::new(AtomicU32::new(0)),
        daily_token_reset_date: Arc::new(std::sync::Mutex::new("2026-11-25".into())),
    }
}

#[tokio::test]
async fn login_obtains_access_token() {
    setup();
    let server = MockServer::start().await;
    let resp = json!({
        "result": {
            "code": "0",
            "msg": "success",
            "data": {
                "accessToken": "imou-tok-12345",
                "expireTime": 604800,
                "currentDomain": server.uri()
            }
        },
        "id": "1"
    });

    Mock::given(method("POST"))
        .and(path("/openapi/accessToken"))
        .respond_with(ResponseTemplate::new(200).set_body_json(resp))
        .mount(&server)
        .await;

    let api = HttpApi::with_base_url(&server.uri()).unwrap();
    let session = api
        .login("test-app-id", &SecretString::from("test-secret"))
        .await
        .unwrap();

    assert_eq!(session.app_id, "test-app-id");
    assert!(session.token_expires_at > 0);
}

#[tokio::test]
async fn error_codes_mapped_correctly() {
    setup();
    let server = MockServer::start().await;

    // TK1002 -> TokenExpired
    Mock::given(method("POST"))
        .and(path("/openapi/listDeviceDetailsByPage"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "result": {
                "code": "TK1002",
                "msg": "token expired"
            }
        })))
        .mount(&server)
        .await;

    let api = HttpApi::with_base_url(&server.uri()).unwrap();
    let s = test_session(&server.uri());

    let err = api.devices(&s).await.unwrap_err();
    assert!(matches!(err, ApiError::TokenExpired));

    // FL1001 -> DeviceLimitExceeded
    let server2 = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/openapi/listDeviceDetailsByPage"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "result": {
                "code": "FL1001",
                "msg": "flow device count limit exceeded"
            }
        })))
        .mount(&server2)
        .await;

    let api2 = HttpApi::with_base_url(&server2.uri()).unwrap();
    let s2 = test_session(&server2.uri());
    let err2 = api2.devices(&s2).await.unwrap_err();
    assert!(matches!(err2, ApiError::DeviceLimitExceeded));
}

#[tokio::test]
async fn devices_parsed_with_channels() {
    setup();
    let server = MockServer::start().await;
    let resp = json!({
        "result": {
            "code": "0",
            "msg": "success",
            "data": {
                "count": 1,
                "deviceList": [
                    {
                        "deviceId": "9H03FA9PAZ5E821",
                        "deviceName": "Cruiser SE",
                        "deviceModel": "IPC-S41FP",
                        "deviceVersion": "V2.680",
                        "status": "online",
                        "deviceAbility": "PT,PTZ,CloseCamera,Siren,WhiteLight",
                        "channels": [
                            {
                                "channelId": "0",
                                "channelName": "Cruiser SE",
                                "status": "online",
                                "channelAbility": "PTZ,AlarmLight"
                            }
                        ]
                    }
                ]
            }
        }
    });

    Mock::given(method("POST"))
        .and(path("/openapi/listDeviceDetailsByPage"))
        .respond_with(ResponseTemplate::new(200).set_body_json(resp))
        .mount(&server)
        .await;

    let api = HttpApi::with_base_url(&server.uri()).unwrap();
    let s = test_session(&server.uri());
    let devices = api.devices(&s).await.unwrap();

    assert_eq!(devices.len(), 1);
    let d = &devices[0];
    assert_eq!(d.serial, "9H03FA9PAZ5E821");
    assert!(d.online);
    assert_eq!(d.channels.len(), 1);
}

#[tokio::test]
async fn ptz_move_and_presets() {
    setup();
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/openapi/controlMovePTZ"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "result": { "code": "0", "msg": "success" }
        })))
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/openapi/getCollection"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "result": {
                "code": "0",
                "msg": "success",
                "data": {
                    "collections": [
                        { "id": 1, "name": "Front Gate" },
                        { "id": 2, "name": "Driveway" }
                    ]
                }
            }
        })))
        .mount(&server)
        .await;

    let api = HttpApi::with_base_url(&server.uri()).unwrap();
    let s = test_session(&server.uri());

    api.ptz_move(&s, "9H03FA9PAZ5E821", 0, 500).await.unwrap();
    let presets = api.collections(&s, "9H03FA9PAZ5E821").await.unwrap();
    assert_eq!(presets.len(), 2);
    assert_eq!(presets[0].name, "Front Gate");
}

#[tokio::test]
async fn settings_privacy_and_siren() {
    setup();
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/openapi/setDeviceCameraStatus"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "result": { "code": "0", "msg": "success" }
        })))
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/openapi/sirenStart"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "result": { "code": "0", "msg": "success" }
        })))
        .mount(&server)
        .await;

    let api = HttpApi::with_base_url(&server.uri()).unwrap();
    let s = test_session(&server.uri());

    let val = api
        .set_setting(
            &s,
            "9H03FA9PAZ5E821",
            SettingKey::Privacy,
            &SettingValue::Switch(true),
        )
        .await
        .unwrap();
    assert_eq!(val, SettingValue::Switch(true));

    let siren_val = api
        .set_setting(
            &s,
            "9H03FA9PAZ5E821",
            SettingKey::Siren,
            &SettingValue::Switch(true),
        )
        .await
        .unwrap();
    assert_eq!(siren_val, SettingValue::Switch(true));
}
