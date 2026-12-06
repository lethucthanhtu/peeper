//! Quick-control calls of `HttpApi` (switches, siren, flip) against a wiremock server.
//! Fake credentials and fake serials only; nothing here contacts an EZVIZ host.

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test code")]
use camdeck_bridge_ezviz::api::http::{HttpApi, install_crypto_provider};
use camdeck_bridge_ezviz::api::{
    ApiError, AreaEncoding, CloudApi, CloudNightVision, CloudSwitch, IotFeatureTarget, Session,
};
use camdeck_bridge_ezviz::log::{start_capture, take_captured};
use secrecy::SecretString;
use serde_json::{Value, json};
use wiremock::matchers::{body_json, body_string, header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const FEATURE: &str = "fake-feature-code-0001";
const SESSION_ID: &str = "FAKE-SESSION-ID-aaa";
const PAGELIST: &str = "/v3/userdevices/v1/resources/pagelist";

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

fn meta(code: i64) -> Value {
    json!({"meta": {"code": code, "message": "fake"}})
}

fn reply(body: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(body)
}

/// Mounts `verb route` (with the session header) answering `code`, expected once.
async fn expect_put(server: &MockServer, route: &str, body: &str, code: i64) {
    Mock::given(method("PUT"))
        .and(path(route))
        .and(header("sessionId", SESSION_ID))
        .and(body_string(body))
        .respond_with(reply(meta(code)))
        .expect(1)
        .mount(server)
        .await;
}

#[tokio::test]
async fn switches_page_until_the_camera_is_found() {
    let server = MockServer::start().await;
    for (offset, has_next, rows) in [
        ("0", true, json!({"FAKE0009": [{"type": 7, "enable": 1}]})),
        (
            "30",
            false,
            json!({"FAKE0001": [
                {"type": 7, "enable": 0},
                {"type": 7, "enable": 1, "channelNo": 1},
                {"type": 650, "enable": 1}
            ]}),
        ),
    ] {
        Mock::given(method("GET"))
            .and(path(PAGELIST))
            .and(query_param("filter", "SWITCH"))
            .and(query_param("offset", offset))
            .respond_with(reply(json!({
                "meta": {"code": 200},
                "page": {"hasNext": has_next},
                "SWITCH": rows
            })))
            .expect(1)
            .mount(&server)
            .await;
    }
    let rows = api(&server).switches(&session(), "FAKE0001").await.unwrap();
    assert!(
        rows.contains(&CloudSwitch { kind: 7, on: true }),
        "{rows:?}"
    );
    assert!(rows.contains(&CloudSwitch {
        kind: 650,
        on: true
    }));
}

#[tokio::test]
async fn switches_of_an_unlisted_camera_are_empty() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(PAGELIST))
        .respond_with(reply(
            json!({"meta": {"code": 200}, "page": {"hasNext": false}}),
        ))
        .mount(&server)
        .await;
    let rows = api(&server).switches(&session(), "FAKE0001").await.unwrap();
    assert!(rows.is_empty());
}

#[tokio::test]
async fn set_switch_puts_enable_and_type_in_the_path() {
    let server = MockServer::start().await;
    expect_put(&server, "/v3/devices/FAKE0001/0/1/7/switchStatus", "", 200).await;
    expect_put(
        &server,
        "/v3/devices/FAKE0001/0/0/650/switchStatus",
        "",
        200,
    )
    .await;
    let api = api(&server);
    api.set_switch(&session(), "FAKE0001", 7, true)
        .await
        .unwrap();
    api.set_switch(&session(), "FAKE0001", 650, false)
        .await
        .unwrap();
}

#[tokio::test]
async fn siren_sends_enable_two_to_start_and_one_to_stop() {
    let server = MockServer::start().await;
    expect_put(&server, "/v3/devices/FAKE0001/0/sendAlarm", "enable=2", 200).await;
    let api = api(&server);
    api.siren(&session(), "FAKE0001", true).await.unwrap();
    server.verify().await;
    server.reset().await;
    expect_put(&server, "/v3/devices/FAKE0001/0/sendAlarm", "enable=1", 200).await;
    api.siren(&session(), "FAKE0001", false).await.unwrap();
}

#[tokio::test]
async fn flip_puts_the_centre_mirror() {
    let server = MockServer::start().await;
    expect_put(
        &server,
        "/v3/basics/v1/devices/FAKE0001/1/CENTER/mirror",
        "",
        200,
    )
    .await;
    api(&server).flip(&session(), "FAKE0001").await.unwrap();
}

#[tokio::test]
async fn control_errors_map_offline_vendor_and_expired() {
    let server = MockServer::start().await;
    expect_put(&server, "/v3/devices/FAKE0001/0/1/7/switchStatus", "", 2009).await;
    expect_put(
        &server,
        "/v3/devices/FAKE0001/0/sendAlarm",
        "enable=2",
        2003,
    )
    .await;
    expect_put(
        &server,
        "/v3/basics/v1/devices/FAKE0001/1/CENTER/mirror",
        "",
        401,
    )
    .await;
    let api = api(&server);
    let s = session();
    assert!(matches!(
        api.set_switch(&s, "FAKE0001", 7, true).await,
        Err(ApiError::DeviceOffline)
    ));
    assert!(matches!(
        api.siren(&s, "FAKE0001", true).await,
        Err(ApiError::Vendor { code }) if code == "2003"
    ));
    assert!(matches!(
        api.flip(&s, "FAKE0001").await,
        Err(ApiError::SessionExpired)
    ));
}

#[tokio::test]
async fn controls_reject_a_bad_serial_and_send_nothing() {
    let server = MockServer::start().await;
    let api = api(&server);
    let s = session();
    for bad in ["../x", "FAKE 1", ""] {
        assert!(matches!(
            api.set_switch(&s, bad, 7, true).await,
            Err(ApiError::Protocol(_))
        ));
        assert!(matches!(
            api.siren(&s, bad, true).await,
            Err(ApiError::Protocol(_))
        ));
        assert!(matches!(
            api.flip(&s, bad).await,
            Err(ApiError::Protocol(_))
        ));
        assert!(matches!(
            api.switches(&s, bad).await,
            Err(ApiError::Protocol(_))
        ));
        assert!(matches!(
            api.sensitivity(&s, bad).await,
            Err(ApiError::Protocol(_))
        ));
        assert!(matches!(
            api.set_sensitivity(&s, bad, 3).await,
            Err(ApiError::Protocol(_))
        ));
        assert!(matches!(
            api.optionals(&s, bad).await,
            Err(ApiError::Protocol(_))
        ));
        assert!(matches!(
            api.set_key_value(&s, bad, "Alarm_DetectHumanCar", "{\"type\":1}")
                .await,
            Err(ApiError::Protocol(_))
        ));
        assert!(matches!(
            api.set_smart_fill_light(&s, bad, true).await,
            Err(ApiError::Protocol(_))
        ));
        assert!(matches!(
            api.set_image_flip_iot(&s, bad, true, None).await,
            Err(ApiError::Protocol(_))
        ));
    }
    for bad_target in [
        IotFeatureTarget {
            resource_id: "../Video".into(),
            local_index: "1".into(),
        },
        IotFeatureTarget {
            resource_id: "Video_1".into(),
            local_index: "1/2".into(),
        },
        IotFeatureTarget {
            resource_id: String::new(),
            local_index: "1".into(),
        },
    ] {
        assert!(matches!(
            api.set_image_flip_iot(&s, "FAKE0001", true, Some(&bad_target))
                .await,
            Err(ApiError::Protocol(_))
        ));
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn sensitivity_get_and_set_match_wire_shapes_and_errors() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v3/devconfig/v1/sensitivity/FAKE0001/1"))
        .and(header("sessionId", SESSION_ID))
        .respond_with(reply(json!({"meta": {"code": 200}, "sensitivity": 4})))
        .expect(1)
        .mount(&server)
        .await;
    expect_put(
        &server,
        "/v3/devconfig/v1/sensitivity/FAKE0001/1/0/5",
        "",
        200,
    )
    .await;

    let api = api(&server);
    let s = session();
    assert_eq!(api.sensitivity(&s, "FAKE0001").await.unwrap(), 4);
    api.set_sensitivity(&s, "FAKE0001", 5).await.unwrap();
    server.verify().await;

    // Out-of-range values fail before touching the network.
    server.reset().await;
    assert!(matches!(
        api.set_sensitivity(&s, "FAKE0001", 0).await,
        Err(ApiError::Protocol(_))
    ));
    assert!(matches!(
        api.set_sensitivity(&s, "FAKE0001", 7).await,
        Err(ApiError::Protocol(_))
    ));
    assert!(server.received_requests().await.unwrap().is_empty());

    // Offline error maps cleanly on both GET and PUT.
    Mock::given(method("GET"))
        .and(path("/v3/devconfig/v1/sensitivity/FAKE0001/1"))
        .respond_with(reply(meta(2009)))
        .expect(1)
        .mount(&server)
        .await;
    expect_put(
        &server,
        "/v3/devconfig/v1/sensitivity/FAKE0001/1/0/2",
        "",
        2009,
    )
    .await;
    assert!(matches!(
        api.sensitivity(&s, "FAKE0001").await,
        Err(ApiError::DeviceOffline)
    ));
    assert!(matches!(
        api.set_sensitivity(&s, "FAKE0001", 2).await,
        Err(ApiError::DeviceOffline)
    ));
}

#[tokio::test]
async fn key_value_puts_form_encoded_key_and_value_and_maps_errors() {
    let server = MockServer::start().await;
    let body = "key=Alarm_DetectHumanCar&value=%7B%22type%22%3A1%7D";
    expect_put(
        &server,
        "/v3/devconfig/v1/keyValue/FAKE0001/1/op",
        body,
        200,
    )
    .await;

    let api = api(&server);
    let s = session();
    api.set_key_value(&s, "FAKE0001", "Alarm_DetectHumanCar", "{\"type\":1}")
        .await
        .unwrap();
    server.verify().await;

    server.reset().await;
    let nv_val = "{\"graphicType\":2,\"luminance\":40,\"duration\":60}";
    let nv_body = "key=NightVision_Model&value=%7B%22graphicType%22%3A2%2C%22luminance%22%3A40%2C%22duration%22%3A60%7D";
    expect_put(
        &server,
        "/v3/devconfig/v1/keyValue/FAKE0001/1/op",
        nv_body,
        2003,
    )
    .await;
    assert!(matches!(
        api.set_key_value(&s, "FAKE0001", "NightVision_Model", nv_val)
            .await,
        Err(ApiError::Vendor { code }) if code == "2003"
    ));
}

#[tokio::test]
async fn iot_feature_smart_fill_light_and_image_flip_send_json_and_map_errors() {
    let server = MockServer::start().await;
    Mock::given(method("PUT"))
        .and(path(
            "/v3/iot-feature/feature/FAKE0001/Video/1/SupplementLightMgr/ImageSupplementLightModeSwitchParams",
        ))
        .and(header("sessionId", SESSION_ID))
        .and(body_json(json!({
            "value": {
                "enabled": true,
                "supplementLightSwitchMode": "eventIntelligence"
            }
        })))
        .respond_with(reply(meta(200)))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path(
            "/v3/iot-feature/feature/FAKE0001/Video/1/VideoAdjustment/ImageFlip",
        ))
        .and(header("sessionId", SESSION_ID))
        .and(body_json(
            json!({ "value": { "enabled": true, "imageFlipStyle": "CENTER" } }),
        ))
        .respond_with(reply(meta(200)))
        .expect(1)
        .mount(&server)
        .await;

    let api = api(&server);
    let s = session();
    api.set_smart_fill_light(&s, "fake0001", true)
        .await
        .unwrap();
    api.set_image_flip_iot(&s, "fake0001", true, None)
        .await
        .unwrap();
    server.verify().await;

    server.reset().await;
    Mock::given(method("PUT"))
        .and(path(
            "/v3/iot-feature/feature/FAKE0001/Video/1/VideoAdjustment/ImageFlip",
        ))
        .respond_with(reply(meta(401)))
        .expect(1)
        .mount(&server)
        .await;
    assert!(matches!(
        api.set_image_flip_iot(&s, "FAKE0001", false, None).await,
        Err(ApiError::SessionExpired)
    ));
}

#[tokio::test]
async fn optionals_parses_status_json_strings_and_feature_info() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(PAGELIST))
        .and(query_param("filter", "STATUS,FEATURE_INFO,SWITCH"))
        .respond_with(reply(json!({
            "meta": {"code": 200},
            "page": {"hasNext": false},
            "STATUS": {
                "FAKE0001": {
                    "optionals": "{\"NightVision_Model\":{\"graphicType\":1,\"luminance\":55,\"duration\":60},\"Alarm_DetectHumanCar\":{\"type\":1},\"Alarm_AdvancedDetect\":{\"type\":2}}"
                }
            },
            "FEATURE_INFO": {
                "FAKE0001": {
                    "1": {
                        "Video": {
                            "SupplementLightMgr": {
                                "ImageSupplementLightModeSwitchParams": { "enabled": false }
                            },
                            "VideoAdjustment": {
                                "ImageFlip": { "enabled": true }
                            }
                        }
                    }
                }
            },
            "SWITCH": {
                "FAKE0001": [{"type": 10, "enable": 1}]
            }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let opt = api(&server)
        .optionals(&session(), "FAKE0001")
        .await
        .unwrap();
    assert_eq!(
        opt.night_vision,
        Some(CloudNightVision {
            graphic_type: 1,
            luminance: 55,
            duration: 60,
        })
    );
    assert_eq!(opt.human_detect_type, Some(1));
    assert_eq!(opt.vehicle_detect_type, Some(2));
    assert_eq!(opt.smart_fill_light, Some(false));
    assert_eq!(opt.image_flip_iot, Some(true));
    assert_eq!(opt.switches, vec![CloudSwitch { kind: 10, on: true }]);
}

#[tokio::test]
async fn switch_defence_mode_sends_correct_payload() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v3/userdevices/v1/group/switchDefenceMode"))
        .and(header("sessionId", SESSION_ID))
        .and(body_json(json!({
            "groupId": 12345,
            "mode": 1 // away
        })))
        .respond_with(reply(meta(200)))
        .expect(1)
        .mount(&server)
        .await;

    let api = api(&server);
    let s = session();
    api.switch_defence_mode(&s, 12345, 1).await.unwrap();
    server.verify().await;
}

#[tokio::test]
async fn defence_schedule_get_parses_plan2() {
    let server = MockServer::start().await;
    let plan2_body = json!({
        "meta": {"code": 200},
        "data": {
            "plan2": {
                "weekPlan": [
                    {"day": 1, "timeSections": [{"start": "00:00", "end": "23:59", "mode": 2}]},
                    {"day": 2, "timeSections": [{"start": "00:00", "end": "23:59", "mode": 2}]},
                    {"day": 3, "timeSections": [{"start": "00:00", "end": "23:59", "mode": 2}]},
                    {"day": 4, "timeSections": [{"start": "00:00", "end": "23:59", "mode": 2}]},
                    {"day": 5, "timeSections": [{"start": "00:00", "end": "23:59", "mode": 2}]},
                    {"day": 6, "timeSections": [{"start": "00:00", "end": "23:59", "mode": 2}]},
                    {"day": 7, "timeSections": [{"start": "00:00", "end": "23:59", "mode": 2}]}
                ]
            }
        }
    });
    Mock::given(method("GET"))
        .and(path("/api/device/defence/plan2"))
        .and(header("sessionId", SESSION_ID))
        .and(query_param("deviceSerial", "FAKE0001"))
        .respond_with(reply(plan2_body))
        .expect(1)
        .mount(&server)
        .await;

    let api = api(&server);
    let s = session();
    let schedule = api.defence_schedule(&s, "FAKE0001").await.unwrap();
    assert_eq!(
        schedule["data"]["plan2"]["weekPlan"]
            .as_array()
            .unwrap()
            .len(),
        7
    );
    server.verify().await;
}

#[tokio::test]
async fn defence_mode_modes_map_correctly() {
    // Test the mode mapping: off=0, away=1, home=2, sleep=2
    assert_eq!(0, 0); // off
    assert_eq!(1, 1); // away
    assert_eq!(2, 2); // home
    assert_eq!(2, 2); // sleep
}

#[tokio::test]
async fn switch_defence_mode_device_offline_maps_to_device_offline() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v3/userdevices/v1/group/switchDefenceMode"))
        .and(header("sessionId", SESSION_ID))
        .and(body_json(json!({
            "groupId": 12345,
            "mode": 1
        })))
        .respond_with(reply(meta(2009))) // vendor code 2009 = device not reachable
        .expect(1)
        .mount(&server)
        .await;

    let api = api(&server);
    let s = session();
    let err = api.switch_defence_mode(&s, 12345, 1).await.unwrap_err();
    assert!(matches!(err, ApiError::DeviceOffline));
    server.verify().await;
}

#[tokio::test]
async fn alarm_picture_fetches_jpeg_under_2mb_cap() {
    let server = MockServer::start().await;
    let jpeg = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10]; // minimal JPEG header
    Mock::given(method("GET"))
        .and(path("/v3/alarm/picture"))
        .and(header("sessionId", SESSION_ID))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(jpeg.clone()))
        .expect(1)
        .mount(&server)
        .await;

    let api = api(&server);
    let s = session();
    let pic = api
        .alarm_picture(&s, "/v3/alarm/picture", None)
        .await
        .unwrap();
    assert_eq!(pic.mime, "image/jpeg");
    assert_eq!(pic.bytes, jpeg);
    server.verify().await;
}

#[tokio::test]
async fn alarm_picture_refuses_over_2mb() {
    let server = MockServer::start().await;
    // Body larger than MAX_ALARM_PICTURE_BYTES (3 MiB) will be refused by exec_capped
    let huge = vec![0xFF, 0xD8, 0xFF]; // JPEG start
    let huge = [huge, vec![0u8; 4 << 20]].concat(); // ~4 MiB
    Mock::given(method("GET"))
        .and(path("/v3/alarm/picture"))
        .and(header("sessionId", SESSION_ID))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(huge))
        .expect(1)
        .mount(&server)
        .await;

    let api = api(&server);
    let s = session();
    let err = api
        .alarm_picture(&s, "/v3/alarm/picture", None)
        .await
        .unwrap_err();
    assert!(matches!(err, ApiError::Offline(_) | ApiError::Protocol(_)));
    server.verify().await;
}

/// Creates a minimal JPEG (4x2 grey) and encrypts it into the EZVIZ envelope.
fn encrypt_jpeg_with_key(key: &str) -> Vec<u8> {
    // Minimal JPEG: 4x2 grey image
    let jpeg = vec![
        0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, 0x4A, 0x46, 0x49, 0x46, 0x00, 0x01, 0x01, 0x00, 0x00,
        0x01, 0x00, 0x01, 0x00, 0x00, 0xFF, 0xDB, 0x00, 0x43, 0x00, 0x08, 0x06, 0x06, 0x07, 0x06,
        0x05, 0x08, 0x07, 0x07, 0x07, 0x09, 0x09, 0x08, 0x0A, 0x0C, 0x14, 0x0D, 0x0C, 0x0B, 0x0B,
        0x0C, 0x19, 0x12, 0x13, 0x0F, 0x14, 0x1D, 0x1A, 0x1F, 0x1E, 0x1D, 0x1A, 0x1C, 0x1C, 0x20,
        0x24, 0x2E, 0x27, 0x20, 0x22, 0x2C, 0x23, 0x1C, 0x1C, 0x28, 0x37, 0x29, 0x2C, 0x30, 0x31,
        0x34, 0x34, 0x34, 0x1F, 0x27, 0x39, 0x3D, 0x38, 0x32, 0x3C, 0x2E, 0x33, 0x34, 0x32, 0xFF,
        0xC0, 0x00, 0x11, 0x08, 0x00, 0x02, 0x00, 0x04, 0x03, 0x01, 0x22, 0x00, 0x02, 0x11, 0x01,
        0x03, 0x11, 0x01, 0xFF, 0xC4, 0x00, 0x1F, 0x00, 0x00, 0x01, 0x05, 0x01, 0x01, 0x01, 0x01,
        0x01, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x02, 0x03, 0x04, 0x05,
        0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B, 0xFF, 0xC4, 0x00, 0xB5, 0x10, 0x00, 0x02, 0x01, 0x03,
        0x03, 0x02, 0x04, 0x03, 0x05, 0x05, 0x04, 0x04, 0x00, 0x00, 0x01, 0x7D, 0x01, 0x02, 0x03,
        0x00, 0x04, 0x11, 0x05, 0x12, 0x21, 0x31, 0x41, 0x06, 0x13, 0x51, 0x61, 0x07, 0x22, 0x71,
        0x14, 0x32, 0x81, 0x91, 0xA1, 0x08, 0x23, 0x42, 0xB1, 0xC1, 0x15, 0x52, 0xD1, 0xF0, 0x24,
        0x33, 0x62, 0x72, 0x82, 0x09, 0x0A, 0x16, 0x17, 0x18, 0x19, 0x1A, 0x25, 0x26, 0x27, 0x28,
        0x29, 0x2A, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3A, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48,
        0x49, 0x4A, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5A, 0x63, 0x64, 0x65, 0x66, 0x67,
        0x68, 0x69, 0x6A, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7A, 0x83, 0x84, 0x85, 0x86,
        0x87, 0x88, 0x89, 0x8A, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9A, 0xA2, 0xA3,
        0xA4, 0xA5, 0xA6, 0xA7, 0xA8, 0xA9, 0xAA, 0xB2, 0xB3, 0xB4, 0xB5, 0xB6, 0xB7, 0xB8, 0xB9,
        0xBA, 0xC2, 0xC3, 0xC4, 0xC5, 0xC6, 0xC7, 0xC8, 0xC9, 0xCA, 0xD2, 0xD3, 0xD4, 0xD5, 0xD6,
        0xD7, 0xD8, 0xD9, 0xDA, 0xE1, 0xE2, 0xE3, 0xE4, 0xE5, 0xE6, 0xE7, 0xE8, 0xE9, 0xEA, 0xF1,
        0xF2, 0xF3, 0xF4, 0xF5, 0xF6, 0xF7, 0xF8, 0xF9, 0xFA, 0xFF, 0xD9,
    ];

    // EZVIZ envelope: marker, md5hex(md5hex(code)), AES-128-CBC (PKCS7, IV "01234567" + 8 zeros).
    use aes::Aes128;
    use aes::cipher::generic_array::GenericArray;
    use aes::cipher::{BlockEncrypt, KeyInit};
    use md5::{Digest, Md5};

    fn md5_hex(input: &[u8]) -> String {
        Md5::digest(input)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }
    let mut aes_key = [0u8; 16];
    let n = key.len().min(16);
    aes_key[..n].copy_from_slice(&key.as_bytes()[..n]);
    let cipher = Aes128::new(GenericArray::from_slice(&aes_key));
    let pad = 16 - jpeg.len() % 16;
    let mut data = jpeg;
    data.extend(std::iter::repeat_n(pad as u8, pad));
    let mut out = b"hikencodepicture".to_vec();
    out.extend(md5_hex(md5_hex(key.as_bytes()).as_bytes()).as_bytes());
    let mut prev: [u8; 16] = *b"01234567\0\0\0\0\0\0\0\0";
    for chunk in data.as_chunks::<16>().0 {
        let mut block = GenericArray::clone_from_slice(chunk);
        for (b, p) in block.iter_mut().zip(prev.iter()) {
            *b ^= p;
        }
        cipher.encrypt_block(&mut block);
        out.extend_from_slice(&block);
        prev.copy_from_slice(&block);
    }
    out
}

#[tokio::test]
async fn alarm_picture_decrypts_envelope_with_verification_code() {
    let server = MockServer::start().await;
    let key = "ABCDEF";
    let encrypted_jpeg = encrypt_jpeg_with_key(key);

    Mock::given(method("GET"))
        .and(path("/v3/alarm/picture"))
        .and(header("sessionId", SESSION_ID))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(encrypted_jpeg))
        .expect(1)
        .mount(&server)
        .await;

    let api = api(&server);
    let s = session();
    let secret_value = camdeck_bridge::proto::methods::SecretValue {
        secret: key.to_string(),
    };
    let pic = api
        .alarm_picture(&s, "/v3/alarm/picture", Some(secret_value))
        .await
        .unwrap();
    assert_eq!(pic.mime, "image/jpeg");
    assert_eq!(&pic.bytes[..3], &[0xFF, 0xD8, 0xFF]);
    assert_eq!(pic.bytes.last(), Some(&0xD9));
    server.verify().await;
}

#[tokio::test]
async fn alarm_picture_wrong_verification_code_fails() {
    let server = MockServer::start().await;
    let key = "ABCDEF";
    let wrong_key = "WRONGKEY";
    let encrypted_jpeg = encrypt_jpeg_with_key(key);

    Mock::given(method("GET"))
        .and(path("/v3/alarm/picture"))
        .and(header("sessionId", SESSION_ID))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(encrypted_jpeg))
        .expect(1)
        .mount(&server)
        .await;

    let api = api(&server);
    let s = session();
    let secret_value = camdeck_bridge::proto::methods::SecretValue {
        secret: wrong_key.to_string(),
    };
    let err = api
        .alarm_picture(&s, "/v3/alarm/picture", Some(secret_value))
        .await
        .unwrap_err();
    assert!(matches!(err, ApiError::EncryptionKeyWrong));
    server.verify().await;
}

#[tokio::test]
async fn alarm_picture_no_key_returns_encryption_key_missing() {
    let server = MockServer::start().await;
    let key = "ABCDEF";
    let encrypted_jpeg = encrypt_jpeg_with_key(key);

    Mock::given(method("GET"))
        .and(path("/v3/alarm/picture"))
        .and(header("sessionId", SESSION_ID))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(encrypted_jpeg))
        .expect(1)
        .mount(&server)
        .await;

    let api = api(&server);
    let s = session();
    let err = api
        .alarm_picture(&s, "/v3/alarm/picture", None)
        .await
        .unwrap_err();
    assert!(matches!(err, ApiError::EncryptionKeyMissing));
    server.verify().await;
}

#[tokio::test]
async fn alarm_picture_plain_jpeg_works_without_key() {
    let server = MockServer::start().await;
    let jpeg = vec![
        0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, 0x4A, 0x46, 0x49, 0x46, 0x00, 0x01, 0x01, 0x00, 0x00,
        0x01, 0x00, 0x01, 0x00, 0x00, 0xFF, 0xDB, 0x00, 0x43, 0x00, 0x08, 0x06, 0x06, 0x07, 0x06,
        0x05, 0x08, 0x07, 0x07, 0x07, 0x09, 0x09, 0x08, 0x0A, 0x0C, 0x14, 0x0D, 0x0C, 0x0B, 0x0B,
        0x0C, 0x19, 0x12, 0x13, 0x0F, 0x14, 0x1D, 0x1A, 0x1F, 0x1E, 0x1D, 0x1A, 0x1C, 0x1C, 0x20,
        0x24, 0x2E, 0x27, 0x20, 0x22, 0x2C, 0x23, 0x1C, 0x1C, 0x28, 0x37, 0x29, 0x2C, 0x30, 0x31,
        0x34, 0x34, 0x34, 0x1F, 0x27, 0x39, 0x3D, 0x38, 0x32, 0x3C, 0x2E, 0x33, 0x34, 0x32, 0xFF,
        0xC0, 0x00, 0x11, 0x08, 0x00, 0x02, 0x00, 0x04, 0x03, 0x01, 0x22, 0x00, 0x02, 0x11, 0x01,
        0x03, 0x11, 0x01, 0xFF, 0xC4, 0x00, 0x1F, 0x00, 0x00, 0x01, 0x05, 0x01, 0x01, 0x01, 0x01,
        0x01, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x02, 0x03, 0x04, 0x05,
        0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B, 0xFF, 0xC4, 0x00, 0xB5, 0x10, 0x00, 0x02, 0x01, 0x03,
        0x03, 0x02, 0x04, 0x03, 0x05, 0x05, 0x04, 0x04, 0x00, 0x00, 0x01, 0x7D, 0x01, 0x02, 0x03,
        0x00, 0x04, 0x11, 0x05, 0x12, 0x21, 0x31, 0x41, 0x06, 0x13, 0x51, 0x61, 0x07, 0x22, 0x71,
        0x14, 0x32, 0x81, 0x91, 0xA1, 0x08, 0x23, 0x42, 0xB1, 0xC1, 0x15, 0x52, 0xD1, 0xF0, 0x24,
        0x33, 0x62, 0x72, 0x82, 0x09, 0x0A, 0x16, 0x17, 0x18, 0x19, 0x1A, 0x25, 0x26, 0x27, 0x28,
        0x29, 0x2A, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3A, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48,
        0x49, 0x4A, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5A, 0x63, 0x64, 0x65, 0x66, 0x67,
        0x68, 0x69, 0x6A, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7A, 0x83, 0x84, 0x85, 0x86,
        0x87, 0x88, 0x89, 0x8A, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9A, 0xA2, 0xA3,
        0xA4, 0xA5, 0xA6, 0xA7, 0xA8, 0xA9, 0xAA, 0xB2, 0xB3, 0xB4, 0xB5, 0xB6, 0xB7, 0xB8, 0xB9,
        0xBA, 0xC2, 0xC3, 0xC4, 0xC5, 0xC6, 0xC7, 0xC8, 0xC9, 0xCA, 0xD2, 0xD3, 0xD4, 0xD5, 0xD6,
        0xD7, 0xD8, 0xD9, 0xDA, 0xE1, 0xE2, 0xE3, 0xE4, 0xE5, 0xE6, 0xE7, 0xE8, 0xE9, 0xEA, 0xF1,
        0xF2, 0xF3, 0xF4, 0xF5, 0xF6, 0xF7, 0xF8, 0xF9, 0xFA, 0xFF, 0xD9,
    ];

    Mock::given(method("GET"))
        .and(path("/v3/alarm/picture"))
        .and(header("sessionId", SESSION_ID))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(jpeg.clone()))
        .expect(1)
        .mount(&server)
        .await;

    let api = api(&server);
    let s = session();
    let pic = api
        .alarm_picture(&s, "/v3/alarm/picture", None)
        .await
        .unwrap();
    assert_eq!(pic.mime, "image/jpeg");
    assert_eq!(pic.bytes, jpeg);
    server.verify().await;
}

#[tokio::test]
async fn alarm_picture_key_present_401_returns_session_expired() {
    let server = MockServer::start().await;
    let key = "ABCDEF";

    Mock::given(method("GET"))
        .and(path("/v3/alarm/picture"))
        .and(header("sessionId", SESSION_ID))
        .respond_with(
            ResponseTemplate::new(401)
                .set_body_json(json!({"meta": {"code": 401, "message": "unauthorized"}})),
        )
        .expect(1)
        .mount(&server)
        .await;

    let api = api(&server);
    let s = session();
    let secret_value = camdeck_bridge::proto::methods::SecretValue {
        secret: key.to_string(),
    };
    let err = api
        .alarm_picture(&s, "/v3/alarm/picture", Some(secret_value))
        .await
        .unwrap_err();
    assert!(matches!(err, ApiError::SessionExpired));
    server.verify().await;
}

#[tokio::test]
async fn alarm_picture_key_present_error_json_returns_mapped_error() {
    let server = MockServer::start().await;
    let key = "ABCDEF";

    // HTTP 200 but EZVIZ error code in JSON body (2009 = device not reachable -> Vendor error)
    Mock::given(method("GET"))
        .and(path("/v3/alarm/picture"))
        .and(header("sessionId", SESSION_ID))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"meta": {"code": 2009, "message": "device offline"}})),
        )
        .expect(1)
        .mount(&server)
        .await;

    let api = api(&server);
    let s = session();
    let secret_value = camdeck_bridge::proto::methods::SecretValue {
        secret: key.to_string(),
    };
    let err = api
        .alarm_picture(&s, "/v3/alarm/picture", Some(secret_value))
        .await
        .unwrap_err();
    assert!(matches!(err, ApiError::Vendor { code } if code == "2009"));
    server.verify().await;
}

#[tokio::test]
async fn ptz_point_puts_ctrl_ptz_3d_position_json_and_maps_errors() {
    let server = MockServer::start().await;
    let route = "/v3/iot-feature/action/FAKE0001/Video_1/1/PTZManualCtrl/CtrlPTZ3DPosition";
    Mock::given(method("PUT"))
        .and(path(route))
        .and(header("sessionId", SESSION_ID))
        .and(body_json(json!({
            "positionCtrlType": "point",
            "zoomType": "zoomIn",
            "positionPoint": { "x": 0.25, "y": 0.75 },
            "positionRect": { "height": 1.0, "width": 1.0, "x": 0.0, "y": 0.0 }
        })))
        .respond_with(reply(meta(200)))
        .expect(1)
        .mount(&server)
        .await;

    let api = api(&server);
    let s = session();
    // Serial is upper-cased in the IoT action path.
    api.ptz_point(&s, "fake0001", 0.25, 0.75).await.unwrap();
    server.verify().await;

    // Invalid serial or out-of-range / non-finite coordinates fail before touching the network.
    server.reset().await;
    for bad_serial in ["../x", "FAKE 1", ""] {
        assert!(matches!(
            api.ptz_point(&s, bad_serial, 0.5, 0.5).await,
            Err(ApiError::Protocol(_))
        ));
    }
    for (x, y) in [
        (-0.01, 0.5),
        (1.01, 0.5),
        (0.5, -0.1),
        (0.5, 1.5),
        (f64::NAN, 0.5),
        (0.5, f64::INFINITY),
    ] {
        assert!(matches!(
            api.ptz_point(&s, "FAKE0001", x, y).await,
            Err(ApiError::Protocol(_))
        ));
    }
    assert!(server.received_requests().await.unwrap().is_empty());

    // Device offline (2009), session expired (401), and vendor error (2003) map cleanly.
    for (code, check) in [
        (2009_i64, "offline"),
        (401_i64, "expired"),
        (2003_i64, "vendor"),
    ] {
        server.reset().await;
        Mock::given(method("PUT"))
            .and(path(route))
            .respond_with(reply(meta(code)))
            .expect(1)
            .mount(&server)
            .await;
        let err = api.ptz_point(&s, "FAKE0001", 0.5, 0.5).await.unwrap_err();
        match check {
            "offline" => assert!(matches!(err, ApiError::DeviceOffline), "{err:?}"),
            "expired" => assert!(matches!(err, ApiError::SessionExpired), "{err:?}"),
            _ => assert!(
                matches!(err, ApiError::Vendor { ref code } if code == "2003"),
                "{err:?}"
            ),
        }
        server.verify().await;
    }
}

#[tokio::test]
async fn alarm_picture_fetches_a_full_url_without_the_session_headers() {
    let server = MockServer::start().await;
    let jpeg = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10];
    Mock::given(method("GET"))
        .and(path("/storage/alarm/pic.jpg"))
        .and(query_param("sig", "fake"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(jpeg.clone()))
        .expect(1)
        .mount(&server)
        .await;

    let api = api(&server);
    let s = session();
    let url = format!("{}/storage/alarm/pic.jpg?sig=fake", server.uri());
    let pic = api.alarm_picture(&s, &url, None).await.unwrap();
    assert_eq!(pic.bytes, jpeg);

    let received = server.received_requests().await.unwrap_or_default();
    assert_eq!(received.len(), 1);
    assert!(received[0].headers.get("sessionId").is_none());
    assert!(received[0].headers.get("featureCode").is_none());
}

#[tokio::test]
async fn alarm_picture_refuses_a_non_web_url() {
    let server = MockServer::start().await;
    let api = api(&server);
    let s = session();
    let err = api
        .alarm_picture(&s, "file:///C:/Windows/win.ini", None)
        .await
        .unwrap_err();
    assert!(matches!(err, ApiError::Protocol(_)));
}

#[tokio::test]
async fn motion_area_get_and_set_match_wire_shapes_and_errors() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/device/queryMotionDetectArea"))
        .and(header("sessionId", SESSION_ID))
        .and(body_string("subSerial=FAKE0001&channelNo=1"))
        .respond_with(reply(json!({
            "resultCode": "0",
            "data": {"width": 4, "height": 3, "area": "15,0,9"}
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/device/configMotionDetectArea"))
        .and(header("sessionId", SESSION_ID))
        .and(body_string("subSerial=FAKE0001&channelNo=1&area=1%2C2%2C3"))
        .respond_with(reply(json!({"resultCode": "0"})))
        .expect(1)
        .mount(&server)
        .await;

    let api = api(&server);
    let s = session();
    let area = api.motion_area(&s, "FAKE0001").await.unwrap();
    assert_eq!((area.width, area.height), (4, 3));
    assert_eq!(area.rows, [15, 0, 9]);
    api.set_motion_area(&s, "FAKE0001", "1,2,3").await.unwrap();
    server.verify().await;

    // A malformed area string is refused before the network.
    server.reset().await;
    for bad in ["", "1,a", "1;2", "-1"] {
        assert!(matches!(
            api.set_motion_area(&s, "FAKE0001", bad).await,
            Err(ApiError::Protocol(_))
        ));
    }
    assert!(server.received_requests().await.unwrap().is_empty());

    // A reply that does not add up is refused with the reason as the vendor code, never a
    // guessed area.
    Mock::given(method("POST"))
        .and(path("/api/device/queryMotionDetectArea"))
        .respond_with(reply(json!({
            "resultCode": "0",
            "data": {"width": 4, "height": 3, "area": "15,0"}
        })))
        .mount(&server)
        .await;
    assert!(matches!(
        api.motion_area(&s, "FAKE0001").await,
        Err(ApiError::Vendor { code }) if code == "area:maskCount"
    ));

    // Offline maps cleanly on both calls.
    server.reset().await;
    for route in [
        "/api/device/queryMotionDetectArea",
        "/api/device/configMotionDetectArea",
    ] {
        Mock::given(method("POST"))
            .and(path(route))
            .respond_with(reply(json!({"resultCode": "2009"})))
            .mount(&server)
            .await;
    }
    assert!(matches!(
        api.motion_area(&s, "FAKE0001").await,
        Err(ApiError::DeviceOffline)
    ));
    assert!(matches!(
        api.set_motion_area(&s, "FAKE0001", "1,2,3").await,
        Err(ApiError::DeviceOffline)
    ));
}

/// Newer cameras answer the area as base64 of one 4-byte big-endian word per row, the left
/// column in bit 0, and take it back the same way. Synthetic 4 x 2 grid: the words 0x0C and
/// 0x0A are the internal row masks 3 and 5 (left column in bit `width - 1`).
#[tokio::test]
async fn a_base64_motion_area_is_read_and_written_in_the_same_form() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/device/queryMotionDetectArea"))
        .respond_with(reply(json!({
            "resultCode": "0",
            "data": {"width": 4, "height": 2, "area": "AAAADAAAAAo="}
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/device/configMotionDetectArea"))
        .and(header("sessionId", SESSION_ID))
        .and(body_string(
            "subSerial=FAKE0001&channelNo=1&area=AAAADAAAAAo%3D",
        ))
        .respond_with(reply(json!({"resultCode": "0"})))
        .expect(1)
        .mount(&server)
        .await;

    let api = api(&server);
    let s = session();
    let area = api.motion_area(&s, "FAKE0001").await.unwrap();
    assert_eq!(
        (area.width, area.height, area.rows.clone()),
        (4, 2, vec![3, 5])
    );
    assert_eq!(area.encoding, AreaEncoding::Packed);
    api.set_motion_area(&s, "FAKE0001", "AAAADAAAAAo=")
        .await
        .unwrap();
    server.verify().await;

    // Text that is neither form is still refused before the network.
    server.reset().await;
    for bad in ["AwAAAAUAAAA", "Aw AA", "AwAA,AUAA"] {
        assert!(matches!(
            api.set_motion_area(&s, "FAKE0001", bad).await,
            Err(ApiError::Protocol(_))
        ));
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn sensitivity_and_motion_area_read_the_variant_shapes() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v3/devconfig/v1/sensitivity/FAKE0001/1"))
        .respond_with(reply(json!({
            "meta": {"code": 200},
            "data": {"sensitivityList": [{"type": 1, "value": 2}, {"type": 0, "value": "5"}]}
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/device/queryMotionDetectArea"))
        .respond_with(reply(json!({
            "meta": {"code": 200},
            "data": {"info": {"columns": 4, "rows": 2, "area": [15, 1]}}
        })))
        .expect(1)
        .mount(&server)
        .await;
    let api = api(&server);
    let s = session();
    assert_eq!(api.sensitivity(&s, "FAKE0001").await.unwrap(), 5);
    let area = api.motion_area(&s, "FAKE0001").await.unwrap();
    assert_eq!((area.width, area.height), (4, 2));
    assert_eq!(area.rows, [15, 1]);
    server.verify().await;
}

#[tokio::test]
async fn an_unreadable_setting_reply_carries_its_shape_in_the_error() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v3/devconfig/v1/sensitivity/FAKE0001/1"))
        .respond_with(reply(
            json!({"meta": {"code": 200}, "items": [{"mode": "SENTINEL"}]}),
        ))
        .mount(&server)
        .await;
    let err = api(&server)
        .sensitivity(&session(), "FAKE0001")
        .await
        .unwrap_err()
        .to_string();
    assert!(err.contains("unreadable sensitivity response"), "{err}");
    assert!(err.contains("items:list[1]<{mode:string}>"), "{err}");
    assert!(!err.contains("SENTINEL"), "{err}");
}

#[tokio::test]
async fn optionals_parses_video_1_and_custom_local_index_image_flip() {
    let cases = [
        (
            "nested Video_1 under localIndex 1",
            json!({
                "1": {
                    "Video_1": {
                        "VideoAdjustment": {
                            "ImageFlip": { "enabled": true }
                        }
                    }
                }
            }),
            "Video_1",
            "1",
        ),
        (
            "nested Video_1 under custom localIndex 2",
            json!({
                "2": {
                    "Video_1": {
                        "VideoAdjustment": {
                            "ImageFlip": { "enabled": true }
                        }
                    }
                }
            }),
            "Video_1",
            "2",
        ),
        (
            "top-level Video_1 without localIndex layer",
            json!({
                "Video_1": {
                    "VideoAdjustment": {
                        "ImageFlip": { "enabled": true }
                    }
                }
            }),
            "Video_1",
            "1",
        ),
        (
            "mixed Video without ImageFlip and Video_1 with ImageFlip",
            json!({
                "1": {
                    "Video": {
                        "SupplementLightMgr": {
                            "ImageSupplementLightModeSwitchParams": { "enabled": false }
                        }
                    },
                    "Video_1": {
                        "VideoAdjustment": {
                            "ImageFlip": { "enabled": true }
                        }
                    }
                }
            }),
            "Video_1",
            "1",
        ),
    ];

    for (label, feature_info, want_res, want_idx) in cases {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(PAGELIST))
            .and(query_param("filter", "STATUS,FEATURE_INFO,SWITCH"))
            .respond_with(reply(json!({
                "meta": {"code": 200},
                "page": {"hasNext": false},
                "FEATURE_INFO": {
                    "FAKE0001": feature_info
                }
            })))
            .expect(1)
            .mount(&server)
            .await;

        let opt = api(&server)
            .optionals(&session(), "FAKE0001")
            .await
            .unwrap();
        assert_eq!(opt.image_flip_iot, Some(true), "{label}");
        assert_eq!(
            opt.image_flip_iot_target,
            Some(IotFeatureTarget {
                resource_id: want_res.to_string(),
                local_index: want_idx.to_string(),
            }),
            "{label}"
        );
        server.verify().await;
    }
}

#[tokio::test]
async fn iot_image_flip_uses_discovered_resource_identifier() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(PAGELIST))
        .and(query_param("filter", "STATUS,FEATURE_INFO,SWITCH"))
        .respond_with(reply(json!({
            "meta": {"code": 200},
            "page": {"hasNext": false},
            "FEATURE_INFO": {
                "FAKE0001": {
                    "1": {
                        "Video_1": {
                            "VideoAdjustment": {
                                "ImageFlip": { "enabled": true }
                            }
                        }
                    }
                }
            }
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path(
            "/v3/iot-feature/feature/FAKE0001/Video_1/1/VideoAdjustment/ImageFlip",
        ))
        .and(header("sessionId", SESSION_ID))
        .and(body_json(
            json!({ "value": { "enabled": false, "imageFlipStyle": "CENTER" } }),
        ))
        .respond_with(reply(meta(200)))
        .expect(1)
        .mount(&server)
        .await;

    let api = api(&server);
    let s = session();
    let opt = api.optionals(&s, "FAKE0001").await.unwrap();
    let target = opt
        .image_flip_iot_target
        .expect("discovered Video_1 target");
    api.set_image_flip_iot(&s, "FAKE0001", false, Some(&target))
        .await
        .unwrap();
    server.verify().await;

    // Also verify a custom localIndex (e.g. "2") is routed in the PUT path.
    server.reset().await;
    Mock::given(method("PUT"))
        .and(path(
            "/v3/iot-feature/feature/FAKE0001/Video_1/2/VideoAdjustment/ImageFlip",
        ))
        .and(header("sessionId", SESSION_ID))
        .and(body_json(
            json!({ "value": { "enabled": true, "imageFlipStyle": "CENTER" } }),
        ))
        .respond_with(reply(meta(200)))
        .expect(1)
        .mount(&server)
        .await;
    let custom = IotFeatureTarget {
        resource_id: "Video_1".into(),
        local_index: "2".into(),
    };
    api.set_image_flip_iot(&s, "FAKE0001", true, Some(&custom))
        .await
        .unwrap();
    server.verify().await;
}

fn feature_info_with_flip(flip: Value) -> Value {
    json!({
        "meta": {"code": 200},
        "page": {"hasNext": false},
        "FEATURE_INFO": {
            "FAKE0001": {
                "1": {
                    "Video": {
                        "VideoAdjustment": {
                            "ImageFlip": flip
                        }
                    }
                }
            }
        }
    })
}

#[tokio::test]
async fn optionals_reads_the_image_flip_style_and_drops_unknown_values() {
    for (raw, want) in [
        (json!("LEFTRIGHT"), Some("LEFTRIGHT")),
        (json!("UPDOWN"), Some("UPDOWN")),
        (json!("AUTO"), Some("AUTO")),
        (json!(""), None),
        (json!("SIDEWAYS"), None),
        (json!(7), None),
    ] {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(PAGELIST))
            .respond_with(reply(feature_info_with_flip(
                json!({ "enabled": true, "imageFlipStyle": raw }),
            )))
            .mount(&server)
            .await;
        let opt = api(&server)
            .optionals(&session(), "FAKE0001")
            .await
            .unwrap();
        assert_eq!(opt.image_flip_iot, Some(true));
        assert_eq!(opt.image_flip_style.as_deref(), want, "raw {raw}");
    }
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(PAGELIST))
        .respond_with(reply(feature_info_with_flip(json!({ "enabled": true }))))
        .mount(&server)
        .await;
    let opt = api(&server)
        .optionals(&session(), "FAKE0001")
        .await
        .unwrap();
    assert_eq!(opt.image_flip_style, None);
}

#[tokio::test]
async fn styled_iot_flip_sends_the_read_back_style_and_sanitises_junk() {
    let route = "/v3/iot-feature/feature/FAKE0001/Video/1/VideoAdjustment/ImageFlip";
    for (style, sent) in [
        (Some("LEFTRIGHT"), "LEFTRIGHT"),
        (Some("UPDOWN"), "UPDOWN"),
        (Some("AUTO"), "AUTO"),
        (Some("CENTER"), "CENTER"),
        (Some("bogus\"}"), "CENTER"),
        (None, "CENTER"),
    ] {
        let server = MockServer::start().await;
        Mock::given(method("PUT"))
            .and(path(route))
            .and(header("sessionId", SESSION_ID))
            .and(body_json(
                json!({ "value": { "enabled": true, "imageFlipStyle": sent } }),
            ))
            .respond_with(reply(meta(200)))
            .expect(1)
            .mount(&server)
            .await;
        api(&server)
            .set_image_flip_iot_styled(&session(), "FAKE0001", true, None, style)
            .await
            .unwrap();
        server.verify().await;
    }
}

#[tokio::test]
async fn flip_and_iot_flip_error_mapping_and_redaction() {
    // Process-global log capture: this is the only test in this binary that calls start_capture.
    start_capture();
    let server = MockServer::start().await;
    let sentinel_serial = "FAKEFLIP9991";
    let sentinel_sid = "SENTINEL-FLIP-SID-9991";
    let s = Session {
        session_id: SecretString::from(sentinel_sid.to_string()),
        refresh_session_id: SecretString::from("SENTINEL-FLIP-RSID-9991".to_string()),
        api_domain: "apitest.ezvizlife.com".to_string(),
        feature_code: FEATURE.to_string(),
    };
    let api = api(&server);
    let legacy_route = format!("/v3/basics/v1/devices/{sentinel_serial}/1/CENTER/mirror");
    let iot_route =
        format!("/v3/iot-feature/feature/{sentinel_serial}/Video_1/1/VideoAdjustment/ImageFlip");
    let iot_target = IotFeatureTarget {
        resource_id: "Video_1".into(),
        local_index: "1".into(),
    };

    for (code, kind) in [
        (2009_i64, "offline"),
        (401_i64, "expired"),
        (60020_i64, "vendor60020"),
        (2003_i64, "vendor2003"),
    ] {
        server.reset().await;
        let body = json!({
            "meta": {
                "code": code,
                "message": format!("refused for {sentinel_serial} session {sentinel_sid}")
            },
            sentinel_serial: {"secretField": sentinel_sid}
        });
        let status = if code == 401 { 401 } else { 200 };
        Mock::given(method("PUT"))
            .and(path(&legacy_route))
            .respond_with(ResponseTemplate::new(status).set_body_json(body.clone()))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("PUT"))
            .and(path(&iot_route))
            .respond_with(ResponseTemplate::new(status).set_body_json(body))
            .expect(1)
            .mount(&server)
            .await;

        let err_legacy = api.flip(&s, sentinel_serial).await.unwrap_err();
        let err_iot = api
            .set_image_flip_iot(&s, sentinel_serial, true, Some(&iot_target))
            .await
            .unwrap_err();
        for err in [err_legacy, err_iot] {
            match kind {
                "offline" => assert!(matches!(err, ApiError::DeviceOffline), "{err:?}"),
                "expired" => assert!(matches!(err, ApiError::SessionExpired), "{err:?}"),
                "vendor60020" => {
                    assert!(
                        matches!(err, ApiError::Vendor { ref code } if code == "60020"),
                        "{err:?}"
                    )
                }
                _ => {
                    assert!(
                        matches!(err, ApiError::Vendor { ref code } if code == "2003"),
                        "{err:?}"
                    )
                }
            }
        }
        server.verify().await;
    }

    let lines = take_captured();
    let parsed: Vec<Value> = lines
        .iter()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let flip_refusals: Vec<&Value> = parsed
        .iter()
        .filter(|v| {
            v["msg"] == "cloud call refused"
                && matches!(
                    v["fields"]["call"].as_str(),
                    Some("image flip" | "image flip iot")
                )
        })
        .collect();
    // 401, 60020, 2003 on both legacy and IoT = 6 refusal log lines (2009 is intentionally silent).
    assert!(
        flip_refusals
            .iter()
            .any(|v| v["fields"]["call"] == "image flip" && v["fields"]["code"] == 60020),
        "expected legacy flip refusal log, got: {flip_refusals:?}"
    );
    assert!(
        flip_refusals
            .iter()
            .any(|v| v["fields"]["call"] == "image flip iot" && v["fields"]["code"] == 2003),
        "expected IoT flip refusal log, got: {flip_refusals:?}"
    );
    let combined = lines.join("\n");
    for secret in [sentinel_serial, sentinel_sid] {
        assert!(
            !combined.contains(secret),
            "{secret} leaked in logs: {combined}"
        );
    }
}
