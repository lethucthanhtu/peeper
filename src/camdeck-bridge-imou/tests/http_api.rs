//! Wiremock tests for the Imou Open Platform API client.

use std::sync::Arc;
use std::sync::atomic::AtomicU32;

use camdeck_bridge::proto::methods::{SettingKey, SettingValue};
use camdeck_bridge_imou::api::client::{HttpApi, install_crypto_provider};
use camdeck_bridge_imou::api::sign::sign_request;
use camdeck_bridge_imou::api::{ApiError, CloudApi, Session};
use camdeck_bridge_imou::devices::to_wire;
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
                "currentDomain": "https://openapi.easy4ip.com"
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

/// A JSON reply past the API cap is refused instead of buffered whole.
#[tokio::test]
async fn json_reply_over_the_api_cap_is_refused() {
    setup();
    let server = MockServer::start().await;
    let resp = json!({
        "result": {
            "code": "0",
            "msg": "success",
            "data": {
                "accessToken": "test-token",
                "expireTime": 604800,
                "currentDomain": "https://openapi.easy4ip.com"
            }
        },
        "id": "1",
        "pad": "a".repeat((4 << 20) + 1)
    });
    Mock::given(method("POST"))
        .and(path("/openapi/accessToken"))
        .respond_with(ResponseTemplate::new(200).set_body_json(resp))
        .mount(&server)
        .await;

    let api = HttpApi::with_base_url(&server.uri()).unwrap();
    let err = api
        .login("test-app-id", &SecretString::from("test-secret"))
        .await
        .expect_err("an oversized reply must be refused");

    assert!(matches!(err, ApiError::Protocol(_)), "{err:?}");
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

#[tokio::test]
async fn night_vision_get_and_set_match_openapi_shape_and_map_modes() {
    setup();
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/openapi/getNightVisionMode"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "result": {
                "code": "0",
                "msg": "success",
                "data": { "mode": "Intelligent", "modes": ["Intelligent", "FullColor", "Infrared", "Off"] }
            }
        })))
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/openapi/setNightVisionMode"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "result": { "code": "0", "msg": "success" }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let api = HttpApi::with_base_url(&server.uri()).unwrap();
    let s = test_session(&server.uri());

    let cur = api
        .get_setting(&s, "9H03FA9PAZ5E821", SettingKey::NightVision)
        .await
        .unwrap();
    assert_eq!(cur, SettingValue::Mode("smart".into()));

    let updated = api
        .set_setting(
            &s,
            "9H03FA9PAZ5E821",
            SettingKey::NightVision,
            &SettingValue::Mode("color".into()),
        )
        .await
        .unwrap();
    assert_eq!(updated, SettingValue::Mode("color".into()));

    // Verify request payload sent Imou mode name "FullColor".
    let reqs = server.received_requests().await.unwrap();
    let set_body: serde_json::Value = serde_json::from_slice(&reqs[1].body).unwrap();
    assert_eq!(set_body["params"]["mode"], "FullColor");
    assert_eq!(set_body["params"]["channelId"], "0");
    assert_eq!(set_body["params"]["deviceId"], "9H03FA9PAZ5E821");

    // Error response maps to DeviceOffline.
    server.reset().await;
    Mock::given(method("POST"))
        .and(path("/openapi/setNightVisionMode"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "result": { "code": "DV1007", "msg": "device offline" }
        })))
        .expect(1)
        .mount(&server)
        .await;
    let err = api
        .set_setting(
            &s,
            "9H03FA9PAZ5E821",
            SettingKey::NightVision,
            &SettingValue::Mode("ir".into()),
        )
        .await
        .unwrap_err();
    assert!(matches!(err, ApiError::DeviceOffline));
}

#[tokio::test]
async fn human_and_vehicle_detection_use_device_camera_status_and_sensitivity_is_unsupported() {
    setup();
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/openapi/getDeviceCameraStatus"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "result": { "code": "0", "msg": "success", "data": { "status": "on" } }
        })))
        .expect(2)
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/openapi/setDeviceCameraStatus"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "result": { "code": "0", "msg": "success" }
        })))
        .expect(2)
        .mount(&server)
        .await;

    let api = HttpApi::with_base_url(&server.uri()).unwrap();
    let s = test_session(&server.uri());

    assert_eq!(
        api.get_setting(&s, "9H03FA9PAZ5E821", SettingKey::HumanDetection)
            .await
            .unwrap(),
        SettingValue::Switch(true)
    );
    assert_eq!(
        api.get_setting(&s, "9H03FA9PAZ5E821", SettingKey::VehicleDetection)
            .await
            .unwrap(),
        SettingValue::Switch(true)
    );
    assert_eq!(
        api.set_setting(
            &s,
            "9H03FA9PAZ5E821",
            SettingKey::HumanDetection,
            &SettingValue::Switch(false)
        )
        .await
        .unwrap(),
        SettingValue::Switch(false)
    );
    assert_eq!(
        api.set_setting(
            &s,
            "9H03FA9PAZ5E821",
            SettingKey::VehicleDetection,
            &SettingValue::Switch(true)
        )
        .await
        .unwrap(),
        SettingValue::Switch(true)
    );

    let reqs = server.received_requests().await.unwrap();
    let human_get: serde_json::Value = serde_json::from_slice(&reqs[0].body).unwrap();
    let vehicle_get: serde_json::Value = serde_json::from_slice(&reqs[1].body).unwrap();
    let human_set: serde_json::Value = serde_json::from_slice(&reqs[2].body).unwrap();
    let vehicle_set: serde_json::Value = serde_json::from_slice(&reqs[3].body).unwrap();
    assert_eq!(human_get["params"]["enableType"], "headerDetect");
    assert_eq!(vehicle_get["params"]["enableType"], "aiCar");
    assert_eq!(human_set["params"]["enableType"], "headerDetect");
    assert_eq!(human_set["params"]["enable"], false);
    assert_eq!(vehicle_set["params"]["enableType"], "aiCar");
    assert_eq!(vehicle_set["params"]["enable"], true);

    // Detection sensitivity is not exposed by Imou Open Platform and sends no request.
    assert!(matches!(
        api.get_setting(&s, "9H03FA9PAZ5E821", SettingKey::DetectionSensitivity)
            .await,
        Err(ApiError::NotSupported)
    ));
    assert!(matches!(
        api.set_setting(
            &s,
            "9H03FA9PAZ5E821",
            SettingKey::DetectionSensitivity,
            &SettingValue::Level(4)
        )
        .await,
        Err(ApiError::NotSupported)
    ));
    assert_eq!(server.received_requests().await.unwrap().len(), 4);
}

#[tokio::test]
async fn alarms_list_includes_pic_url_when_present() {
    setup();
    let server = MockServer::start().await;
    let resp = json!({
        "result": {
            "code": "0",
            "msg": "success",
            "data": {
                "alarms": [
                    {
                        "alarmId": "ALM-001",
                        "deviceId": "9H03FA9PAZ5E821",
                        "channelId": "0",
                        "time": 1700000000,
                        "alarmType": "motion",
                        "picUrl": "https://imou.example.com/alarms/ALM-001.jpg"
                    },
                    {
                        "alarmId": "ALM-002",
                        "deviceId": "9H03FA9PAZ5E821",
                        "channelId": "0",
                        "time": 1700000100,
                        "alarmType": "person",
                        "picUrl": null
                    }
                ]
            }
        }
    });

    Mock::given(method("POST"))
        .and(path("/openapi/getAlarmMessage"))
        .respond_with(ResponseTemplate::new(200).set_body_json(resp))
        .mount(&server)
        .await;

    let api = HttpApi::with_base_url(&server.uri()).unwrap();
    let s = test_session(&server.uri());
    let alarms = api.alarms(&s, Some("9H03FA9PAZ5E821"), None).await.unwrap();

    assert_eq!(alarms.len(), 2);
    assert_eq!(alarms[0].id, "ALM-001");
    assert_eq!(
        alarms[0].pic_url,
        Some("https://imou.example.com/alarms/ALM-001.jpg".to_string())
    );
    assert_eq!(alarms[1].id, "ALM-002");
    assert_eq!(alarms[1].pic_url, None);
    server.verify().await;
}

#[tokio::test]
async fn detection_area_get_and_set_match_openapi_shape() {
    setup();
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/openapi/getDeviceAlarmParam"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "result": {
                "code": "0",
                "msg": "success",
                "data": { "row": 2, "column": 3, "region": "7,1", "enable": true }
            }
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/openapi/setDeviceAlarmRegion"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "result": { "code": "0", "msg": "success" }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let api = HttpApi::with_base_url(&server.uri()).unwrap();
    let s = test_session(&server.uri());

    let SettingValue::Area(cur) = api
        .get_setting(&s, "9H03FA9PAZ5E821", SettingKey::DetectionArea)
        .await
        .unwrap()
    else {
        panic!("expected an area");
    };
    assert_eq!((cur.rows, cur.cols), (2, 3));
    assert_eq!(cur.cells, "111001", "left column is the high bit");

    let mut want = cur.clone();
    want.cells = "100011".into();
    let out = api
        .set_setting(
            &s,
            "9H03FA9PAZ5E821",
            SettingKey::DetectionArea,
            &SettingValue::Area(want.clone()),
        )
        .await
        .unwrap();
    assert_eq!(out, SettingValue::Area(want));

    let reqs = server.received_requests().await.unwrap();
    let set_body: serde_json::Value = serde_json::from_slice(&reqs[1].body).unwrap();
    assert_eq!(set_body["params"]["region"], "4,3");
    assert_eq!(set_body["params"]["channelId"], "0");
    assert_eq!(set_body["params"]["deviceId"], "9H03FA9PAZ5E821");

    // A malformed region is refused rather than guessed.
    server.reset().await;
    Mock::given(method("POST"))
        .and(path("/openapi/getDeviceAlarmParam"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "result": {
                "code": "0",
                "msg": "success",
                "data": { "row": 2, "column": 3, "region": "7" }
            }
        })))
        .mount(&server)
        .await;
    let err = api
        .get_setting(&s, "9H03FA9PAZ5E821", SettingKey::DetectionArea)
        .await
        .unwrap_err();
    assert!(matches!(err, ApiError::Protocol(_)), "{err:?}");
}

fn assert_signed_envelope(body: &serde_json::Value, app_id: &str, app_secret: &str) {
    let sys = &body["system"];
    assert_eq!(sys["ver"], "1.0");
    assert_eq!(sys["appId"], app_id);
    let Some(time) = sys["time"].as_i64() else {
        panic!("expected system.time i64");
    };
    let Some(nonce) = sys["nonce"].as_str() else {
        panic!("expected system.nonce str");
    };
    let Some(sign) = sys["sign"].as_str() else {
        panic!("expected system.sign str");
    };
    assert_eq!(sign, sign_request(time, nonce, app_secret));
}

#[tokio::test]
async fn frame_reverse_status_reads_normal_and_reverse() {
    setup();
    let server = MockServer::start().await;
    let api = HttpApi::with_base_url(&server.uri()).unwrap();
    let s = test_session(&server.uri());

    // "reverse" -> Switch(true)
    Mock::given(method("POST"))
        .and(path("/openapi/frameReverseStatus"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "result": {
                "code": "0",
                "msg": "success",
                "data": { "direction": "reverse" }
            }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let rev = api
        .get_setting(&s, "FAKE0001", SettingKey::ImageFlip)
        .await
        .unwrap();
    assert_eq!(rev, SettingValue::Switch(true));

    let reqs = server.received_requests().await.unwrap();
    let body: serde_json::Value = serde_json::from_slice(&reqs[0].body).unwrap();
    assert_signed_envelope(&body, "test-app-id", "test-app-secret");
    assert_eq!(body["params"]["token"], "test-access-token");
    assert_eq!(body["params"]["deviceId"], "FAKE0001");
    assert_eq!(body["params"]["channelId"], "0");

    // "normal" -> Switch(false)
    server.reset().await;
    Mock::given(method("POST"))
        .and(path("/openapi/frameReverseStatus"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "result": {
                "code": "0",
                "msg": "success",
                "data": { "direction": "normal" }
            }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let norm = api
        .get_setting(&s, "FAKE0001", SettingKey::ImageFlip)
        .await
        .unwrap();
    assert_eq!(norm, SettingValue::Switch(false));

    // Invalid direction -> ApiError::Protocol
    server.reset().await;
    Mock::given(method("POST"))
        .and(path("/openapi/frameReverseStatus"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "result": {
                "code": "0",
                "msg": "success",
                "data": { "direction": "sideways" }
            }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = api
        .get_setting(&s, "FAKE0001", SettingKey::ImageFlip)
        .await
        .unwrap_err();
    assert!(matches!(err, ApiError::Protocol(_)), "{err:?}");

    // Missing direction -> ApiError::Protocol
    server.reset().await;
    Mock::given(method("POST"))
        .and(path("/openapi/frameReverseStatus"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "result": {
                "code": "0",
                "msg": "success",
                "data": {}
            }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = api
        .get_setting(&s, "FAKE0001", SettingKey::ImageFlip)
        .await
        .unwrap_err();
    assert!(matches!(err, ApiError::Protocol(_)), "{err:?}");
}

#[tokio::test]
async fn modify_frame_reverse_status_writes_and_maps_errors() {
    setup();
    let server = MockServer::start().await;
    let api = HttpApi::with_base_url(&server.uri()).unwrap();
    let s = test_session(&server.uri());

    Mock::given(method("POST"))
        .and(path("/openapi/modifyFrameReverseStatus"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "result": { "code": "0", "msg": "success" }
        })))
        .expect(2)
        .mount(&server)
        .await;

    let on = api
        .set_setting(
            &s,
            "FAKE0001",
            SettingKey::ImageFlip,
            &SettingValue::Switch(true),
        )
        .await
        .unwrap();
    assert_eq!(on, SettingValue::Switch(true));

    let off = api
        .set_setting(
            &s,
            "FAKE0001",
            SettingKey::ImageFlip,
            &SettingValue::Switch(false),
        )
        .await
        .unwrap();
    assert_eq!(off, SettingValue::Switch(false));

    let reqs = server.received_requests().await.unwrap();
    let body_on: serde_json::Value = serde_json::from_slice(&reqs[0].body).unwrap();
    let body_off: serde_json::Value = serde_json::from_slice(&reqs[1].body).unwrap();
    assert_signed_envelope(&body_on, "test-app-id", "test-app-secret");
    assert_eq!(body_on["params"]["token"], "test-access-token");
    assert_eq!(body_on["params"]["deviceId"], "FAKE0001");
    assert_eq!(body_on["params"]["channelId"], "0");
    assert_eq!(body_on["params"]["direction"], "reverse");

    assert_signed_envelope(&body_off, "test-app-id", "test-app-secret");
    assert_eq!(body_off["params"]["token"], "test-access-token");
    assert_eq!(body_off["params"]["deviceId"], "FAKE0001");
    assert_eq!(body_off["params"]["channelId"], "0");
    assert_eq!(body_off["params"]["direction"], "normal");

    // DV1007 -> DeviceOffline
    server.reset().await;
    Mock::given(method("POST"))
        .and(path("/openapi/modifyFrameReverseStatus"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "result": { "code": "DV1007", "msg": "device offline" }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = api
        .set_setting(
            &s,
            "FAKE0001",
            SettingKey::ImageFlip,
            &SettingValue::Switch(true),
        )
        .await
        .unwrap_err();
    assert!(matches!(err, ApiError::DeviceOffline), "{err:?}");

    // TK1002 -> TokenExpired
    server.reset().await;
    Mock::given(method("POST"))
        .and(path("/openapi/modifyFrameReverseStatus"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "result": { "code": "TK1002", "msg": "token expired" }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = api
        .set_setting(
            &s,
            "FAKE0001",
            SettingKey::ImageFlip,
            &SettingValue::Switch(false),
        )
        .await
        .unwrap_err();
    assert!(matches!(err, ApiError::TokenExpired), "{err:?}");
}

#[tokio::test]
async fn modify_frame_reverse_status_maps_dv1019_to_not_supported() {
    setup();
    let server = MockServer::start().await;
    let api = HttpApi::with_base_url(&server.uri()).unwrap();
    let s = test_session(&server.uri());

    Mock::given(method("POST"))
        .and(path("/openapi/modifyFrameReverseStatus"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "result": { "code": "DV1019", "msg": "function not supported" }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = api
        .set_setting(
            &s,
            "FAKE0001",
            SettingKey::ImageFlip,
            &SettingValue::Switch(true),
        )
        .await
        .unwrap_err();
    assert!(matches!(err, ApiError::NotSupported), "{err:?}");
}

#[tokio::test]
async fn frame_reverse_status_maps_dv1026_to_not_supported() {
    setup();
    let server = MockServer::start().await;
    let api = HttpApi::with_base_url(&server.uri()).unwrap();
    let s = test_session(&server.uri());

    Mock::given(method("POST"))
        .and(path("/openapi/frameReverseStatus"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "result": { "code": "DV1026", "msg": "capability not supported" }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = api
        .get_setting(&s, "FAKE0001", SettingKey::ImageFlip)
        .await
        .unwrap_err();
    assert!(matches!(err, ApiError::NotSupported), "{err:?}");
}
#[tokio::test]
async fn device_abilities_gate_image_flip_on_frame_reverse() {
    setup();
    let server = MockServer::start().await;
    let resp = json!({
        "result": {
            "code": "0",
            "msg": "success",
            "data": {
                "count": 3,
                "deviceList": [
                    {
                        "deviceId": "FAKE0001",
                        "deviceName": "With Device FrameReverse",
                        "status": "online",
                        "deviceAbility": "PT,FrameReverse,CloseCamera",
                        "channels": [
                            {
                                "channelId": "0",
                                "channelName": "Ch0",
                                "status": "online",
                                "channelAbility": ""
                            }
                        ]
                    },
                    {
                        "deviceId": "FAKE0002",
                        "deviceName": "With Channel FrameReverse",
                        "status": "online",
                        "deviceAbility": "CloseCamera",
                        "channels": [
                            {
                                "channelId": "0",
                                "channelName": "Ch0",
                                "status": "online",
                                "channelAbility": "framereverse"
                            }
                        ]
                    },
                    {
                        "deviceId": "FAKE0003",
                        "deviceName": "Without FrameReverse",
                        "status": "online",
                        "deviceAbility": "CloseCamera,Siren",
                        "channels": [
                            {
                                "channelId": "0",
                                "channelName": "Ch0",
                                "status": "online",
                                "channelAbility": "WhiteLight"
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
        .expect(1)
        .mount(&server)
        .await;

    let api = HttpApi::with_base_url(&server.uri()).unwrap();
    let s = test_session(&server.uri());
    let devices = api.devices(&s).await.unwrap();
    assert_eq!(devices.len(), 3);

    let w1 = to_wire("imo-test", &devices[0]);
    let w2 = to_wire("imo-test", &devices[1]);
    let w3 = to_wire("imo-test", &devices[2]);

    assert!(w1.capabilities.controls.image_flip);
    assert!(w2.capabilities.controls.image_flip);
    assert!(!w3.capabilities.controls.image_flip);
}

/// Mounts one `getCollection` answer that serves `times` calls, then yields to later mounts.
async fn mount_collections(server: &MockServer, list: serde_json::Value, times: u64) {
    Mock::given(method("POST"))
        .and(path("/openapi/getCollection"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "result": { "code": "0", "msg": "success", "data": { "collections": list } }
        })))
        .up_to_n_times(times)
        .mount(server)
        .await;
}

async fn mount_ok(server: &MockServer, endpoint: &str, expect: u64) {
    Mock::given(method("POST"))
        .and(path(format!("/openapi/{endpoint}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "result": { "code": "0", "msg": "success" }
        })))
        .expect(expect)
        .mount(server)
        .await;
}

#[tokio::test]
async fn set_collection_posts_and_finds_the_new_point_by_diffing_the_list() {
    setup();
    let server = MockServer::start().await;
    mount_ok(&server, "setCollection", 1).await;
    mount_collections(
        &server,
        json!([{ "id": 1, "name": "Porch" }, { "id": 2, "name": "Driveway" }]),
        1,
    )
    .await;
    mount_collections(
        &server,
        json!([
            { "id": 1, "name": "Porch" },
            { "id": 2, "name": "Driveway" },
            { "id": 5, "name": "Yard" }
        ]),
        1,
    )
    .await;

    let api = HttpApi::with_base_url(&server.uri()).unwrap();
    let s = test_session(&server.uri());
    let id = api.set_collection(&s, "FAKE0001", "Yard").await.unwrap();
    assert_eq!(id, 5);

    let reqs = server.received_requests().await.unwrap();
    assert_eq!(reqs.len(), 3);
    let set_body: serde_json::Value = serde_json::from_slice(&reqs[1].body).unwrap();
    assert_signed_envelope(&set_body, "test-app-id", "test-app-secret");
    assert_eq!(set_body["params"]["token"], "test-access-token");
    assert_eq!(set_body["params"]["deviceId"], "FAKE0001");
    assert_eq!(set_body["params"]["channelId"], "0");
    assert_eq!(set_body["params"]["name"], "Yard");
}

#[tokio::test]
async fn set_collection_refuses_a_taken_name_without_calling_the_cloud_write() {
    setup();
    let server = MockServer::start().await;
    mount_ok(&server, "setCollection", 0).await;
    mount_collections(&server, json!([{ "id": 1, "name": "Porch" }]), 5).await;

    let api = HttpApi::with_base_url(&server.uri()).unwrap();
    let s = test_session(&server.uri());
    let err = api
        .set_collection(&s, "FAKE0001", "Porch")
        .await
        .unwrap_err();
    assert!(
        matches!(err, ApiError::Vendor { ref code, .. } if code == "PRESET_AMBIGUOUS"),
        "{err:?}"
    );
}

#[tokio::test]
async fn set_collection_errors_when_no_new_point_or_several_appear() {
    setup();
    // No new point (list unchanged or empty) is a protocol error, never a guess.
    for (before, after) in [
        (
            json!([{ "id": 2, "name": "A" }]),
            json!([{ "id": 2, "name": "A" }]),
        ),
        (json!([]), json!([])),
    ] {
        let server = MockServer::start().await;
        mount_ok(&server, "setCollection", 1).await;
        mount_collections(&server, before, 1).await;
        mount_collections(&server, after, 1).await;
        let api = HttpApi::with_base_url(&server.uri()).unwrap();
        let s = test_session(&server.uri());
        let err = api.set_collection(&s, "FAKE0001", "New").await.unwrap_err();
        assert!(matches!(err, ApiError::Protocol(_)), "{err:?}");
    }
    // The list changed under us: two new points appeared, so the saved one is ambiguous.
    let server = MockServer::start().await;
    mount_ok(&server, "setCollection", 1).await;
    mount_collections(&server, json!([{ "id": 1, "name": "A" }]), 1).await;
    mount_collections(
        &server,
        json!([
            { "id": 1, "name": "A" },
            { "id": 2, "name": "New" },
            { "id": 3, "name": "Other" }
        ]),
        1,
    )
    .await;
    let api = HttpApi::with_base_url(&server.uri()).unwrap();
    let s = test_session(&server.uri());
    let err = api.set_collection(&s, "FAKE0001", "New").await.unwrap_err();
    assert!(
        matches!(err, ApiError::Vendor { ref code, .. } if code == "PRESET_AMBIGUOUS"),
        "{err:?}"
    );
}

#[tokio::test]
async fn rename_and_delete_refuse_duplicate_names_and_never_write() {
    setup();
    let server = MockServer::start().await;
    mount_ok(&server, "modifyCollection", 0).await;
    mount_ok(&server, "deleteCollection", 0).await;
    mount_collections(
        &server,
        json!([
            { "id": 1, "name": "Porch" },
            { "id": 2, "name": "Porch" },
            { "id": 3, "name": "Gate" }
        ]),
        10,
    )
    .await;
    let api = HttpApi::with_base_url(&server.uri()).unwrap();
    let s = test_session(&server.uri());

    for id in [1, 2] {
        let err = api.rename_collection(&s, "FAKE0001", id, "Side").await;
        assert!(
            matches!(err, Err(ApiError::Vendor { ref code, .. }) if code == "PRESET_AMBIGUOUS"),
            "{err:?}"
        );
        let err = api.delete_collection(&s, "FAKE0001", id).await;
        assert!(
            matches!(err, Err(ApiError::Vendor { ref code, .. }) if code == "PRESET_AMBIGUOUS"),
            "{err:?}"
        );
    }
    // Renaming onto a name another point already has is refused too.
    let err = api.rename_collection(&s, "FAKE0001", 3, "Porch").await;
    assert!(
        matches!(err, Err(ApiError::Vendor { ref code, .. }) if code == "PRESET_AMBIGUOUS"),
        "{err:?}"
    );
}

#[tokio::test]
async fn a_changed_list_never_hits_another_point() {
    setup();
    // Id 2 was in the app's list, but the cloud list no longer has it.
    let server = MockServer::start().await;
    mount_ok(&server, "modifyCollection", 0).await;
    mount_ok(&server, "deleteCollection", 0).await;
    mount_collections(&server, json!([{ "id": 1, "name": "Porch" }]), 10).await;
    let api = HttpApi::with_base_url(&server.uri()).unwrap();
    let s = test_session(&server.uri());
    let err = api.rename_collection(&s, "FAKE0001", 2, "Side").await;
    assert!(
        matches!(err, Err(ApiError::Vendor { ref code, .. }) if code == "DV1002"),
        "{err:?}"
    );
    let err = api.delete_collection(&s, "FAKE0001", 2).await;
    assert!(
        matches!(err, Err(ApiError::Vendor { ref code, .. }) if code == "DV1002"),
        "{err:?}"
    );
}
#[tokio::test]
async fn rename_collection_looks_up_old_name_and_calls_modify_collection() {
    setup();
    let server = MockServer::start().await;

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
        .expect(2)
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/openapi/modifyCollection"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "result": { "code": "0", "msg": "success" }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let api = HttpApi::with_base_url(&server.uri()).unwrap();
    let s = test_session(&server.uri());

    api.rename_collection(&s, "FAKE0001", 2, "Side Yard")
        .await
        .unwrap();

    let reqs = server.received_requests().await.unwrap();
    assert_eq!(reqs.len(), 2);
    let mod_body: serde_json::Value = serde_json::from_slice(&reqs[1].body).unwrap();
    assert_signed_envelope(&mod_body, "test-app-id", "test-app-secret");
    assert_eq!(mod_body["params"]["token"], "test-access-token");
    assert_eq!(mod_body["params"]["deviceId"], "FAKE0001");
    assert_eq!(mod_body["params"]["channelId"], "0");
    assert_eq!(mod_body["params"]["oldName"], "Driveway");
    assert_eq!(mod_body["params"]["newName"], "Side Yard");

    // Unknown id returns DV1002 without calling modifyCollection.
    let err = api
        .rename_collection(&s, "FAKE0001", 99, "Missing")
        .await
        .unwrap_err();
    assert!(
        matches!(err, ApiError::Vendor { ref code, .. } if code == "DV1002"),
        "{err:?}"
    );
}

#[tokio::test]
async fn delete_collection_looks_up_name_and_calls_delete_collection() {
    setup();
    let server = MockServer::start().await;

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
        .expect(2)
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/openapi/deleteCollection"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "result": { "code": "0", "msg": "success" }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let api = HttpApi::with_base_url(&server.uri()).unwrap();
    let s = test_session(&server.uri());

    api.delete_collection(&s, "FAKE0001", 1).await.unwrap();

    let reqs = server.received_requests().await.unwrap();
    assert_eq!(reqs.len(), 2);
    let del_body: serde_json::Value = serde_json::from_slice(&reqs[1].body).unwrap();
    assert_signed_envelope(&del_body, "test-app-id", "test-app-secret");
    assert_eq!(del_body["params"]["token"], "test-access-token");
    assert_eq!(del_body["params"]["deviceId"], "FAKE0001");
    assert_eq!(del_body["params"]["channelId"], "0");
    assert_eq!(del_body["params"]["names"], json!(["Front Gate"]));

    // Unknown id returns DV1002 without calling deleteCollection.
    let err = api.delete_collection(&s, "FAKE0001", 99).await.unwrap_err();
    assert!(
        matches!(err, ApiError::Vendor { ref code, .. } if code == "DV1002"),
        "{err:?}"
    );
}
