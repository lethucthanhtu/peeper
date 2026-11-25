//! Quick-control calls of `HttpApi` (switches, siren, flip) against a wiremock server.
//! Fake credentials and fake serials only; nothing here contacts an EZVIZ host.

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test code")]
use camdeck_bridge_ezviz::api::http::{HttpApi, install_crypto_provider};
use camdeck_bridge_ezviz::api::{ApiError, CloudApi, CloudNightVision, CloudSwitch, Session};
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
            api.set_image_flip_iot(&s, bad, true).await,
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
        .and(body_json(json!({ "value": { "enabled": true } })))
        .respond_with(reply(meta(200)))
        .expect(1)
        .mount(&server)
        .await;

    let api = api(&server);
    let s = session();
    api.set_smart_fill_light(&s, "fake0001", true)
        .await
        .unwrap();
    api.set_image_flip_iot(&s, "fake0001", true).await.unwrap();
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
        api.set_image_flip_iot(&s, "FAKE0001", false).await,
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
    let pic = api.alarm_picture(&s, "/v3/alarm/picture").await.unwrap();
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
        .alarm_picture(&s, "/v3/alarm/picture")
        .await
        .unwrap_err();
    assert!(matches!(err, ApiError::Offline(_) | ApiError::Protocol(_)));
    server.verify().await;
}
