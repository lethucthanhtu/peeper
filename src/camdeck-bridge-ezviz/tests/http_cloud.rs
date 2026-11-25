//! Cloud recordings of `HttpApi` (`/v3/clouds/videos/list` and the pagelist `CLOUD` plan
//! flag) against a wiremock server. Fake credentials and fake serials only; nothing here
//! contacts an EZVIZ host.

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test code")]
use camdeck_bridge_ezviz::api::http::{HttpApi, install_crypto_provider};
use camdeck_bridge_ezviz::api::{ApiError, CloudApi, CloudVideo, Session};
use secrecy::SecretString;
use serde_json::{Value, json};
use wiremock::matchers::{header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const FEATURE: &str = "fake-feature-code-0001";
const SESSION_ID: &str = "FAKE-SESSION-ID-aaa";
const VIDEOS: &str = "/v3/clouds/videos/list";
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

fn reply(body: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(body)
}

#[tokio::test]
async fn videos_ask_for_the_camera_and_parse_the_list() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(VIDEOS))
        .and(header("sessionId", SESSION_ID))
        .and(query_param("deviceSerial", "FAKE0001"))
        .and(query_param("channelNo", "1"))
        .and(query_param("videoType", "2"))
        .and(query_param("limit", "100"))
        .respond_with(reply(json!({
            "meta": {"code": 200},
            "videos": [
                {"seqId": "2", "startTime": 1_735_692_000_000_i64, "stopTime": 1_735_692_060_000_i64,
                 "streamUrl": "https://example.invalid/fake", "checkSum": "fake"},
                {"seqId": "1", "startTime": 1_735_690_200_000_i64, "stopTime": 1_735_690_230_000_i64}
            ]
        })))
        .expect(1)
        .mount(&server)
        .await;
    let got = api(&server)
        .cloud_videos(&session(), "FAKE0001")
        .await
        .unwrap();
    assert_eq!(
        got,
        vec![
            CloudVideo {
                start_unix: 1_735_690_200,
                stop_unix: 1_735_690_230
            },
            CloudVideo {
                start_unix: 1_735_692_000,
                stop_unix: 1_735_692_060
            },
        ]
    );
}

#[tokio::test]
async fn an_empty_answer_is_no_recordings() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(VIDEOS))
        .respond_with(reply(json!({"meta": {"code": 200}, "videos": []})))
        .mount(&server)
        .await;
    let got = api(&server)
        .cloud_videos(&session(), "FAKE0001")
        .await
        .unwrap();
    assert!(got.is_empty());
}

#[tokio::test]
async fn videos_map_offline_expired_and_vendor_errors() {
    for (body, want) in [
        (json!({"meta": {"code": 2009}}), "offline"),
        (json!({"meta": {"code": 401}}), "expired"),
        (json!({"meta": {"code": 60020}}), "vendor"),
    ] {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(VIDEOS))
            .respond_with(reply(body))
            .mount(&server)
            .await;
        let err = api(&server)
            .cloud_videos(&session(), "FAKE0001")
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
async fn a_bad_serial_is_refused_before_any_request() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(VIDEOS))
        .respond_with(reply(json!({"meta": {"code": 200}})))
        .expect(0)
        .mount(&server)
        .await;
    assert!(
        api(&server)
            .cloud_videos(&session(), "../FAKE")
            .await
            .is_err()
    );
}

#[tokio::test]
async fn the_cloud_plan_comes_from_the_pagelist_cloud_status() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(PAGELIST))
        .respond_with(reply(json!({
            "meta": {"code": 200},
            "page": {"hasNext": false},
            "deviceInfos": [
                {"deviceSerial": "FAKE0001", "status": 1},
                {"deviceSerial": "FAKE0002", "status": 1},
                {"deviceSerial": "FAKE0003", "status": 1},
                {"deviceSerial": "FAKE0004", "status": 1}
            ],
            "CLOUD": {
                "FAKE0001": {"status": 1},
                "FAKE0002": {"status": 2},
                "FAKE0003": {"status": "1"}
            }
        })))
        .mount(&server)
        .await;
    let devices = api(&server).devices(&session()).await.unwrap();
    let plans: Vec<(&str, bool)> = devices
        .iter()
        .map(|d| (d.serial.as_str(), d.cloud_plan))
        .collect();
    assert_eq!(
        plans,
        vec![
            ("FAKE0001", true),
            // Expired.
            ("FAKE0002", false),
            ("FAKE0003", true),
            // No CLOUD entry: no plan.
            ("FAKE0004", false),
        ]
    );
}

/// Alarm list fixture: the numeric `ext.alarmType` wins over `subType`, the doorbell
/// `subType` 2701 is read when `ext.alarmType` is 0, and the title is carried along for
/// the classifier (recon `ezviz-alarms.md` §2). Fake serials only.
#[tokio::test]
async fn alarms_read_ext_alarm_type_sub_type_and_title() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v3/unifiedmsg/list"))
        .and(header("sessionId", SESSION_ID))
        .respond_with(reply(json!({
            "meta": {"code": 200},
            "data": {"list": [
                {"msgId": "m3", "deviceSerial": "FAKE0001", "time": "2025-01-01T10:00:00Z",
                 "subType": "9904", "ext": {"alarmType": 10002}, "title": "Human detected"},
                {"msgId": "m2", "deviceSerial": "FAKE0001", "time": "2025-01-01T09:00:00Z",
                 "subType": "2701", "ext": "{\"alarmType\":0}", "detail": "Someone rang"},
                {"msgId": "m1", "deviceSerial": "FAKE0002", "time": "2025-01-01T08:00:00Z",
                 "subType": "9904", "sampleName": "Vehicle detected"}
            ]}
        })))
        .expect(1)
        .mount(&server)
        .await;
    let got = api(&server).alarms(&session(), None).await.unwrap();
    let rows: Vec<_> = got
        .iter()
        .map(|a| (a.raw_kind.as_str(), a.title.as_deref()))
        .collect();
    assert_eq!(
        rows,
        vec![
            ("10002", Some("Human detected")),
            ("2701", Some("Someone rang")),
            ("9904", Some("Vehicle detected")),
        ]
    );
    let kinds: Vec<_> = got
        .iter()
        .map(|a| {
            camdeck_bridge_ezviz::alarms::classify_kind(
                &a.raw_kind,
                a.title.as_deref().unwrap_or(""),
            )
        })
        .collect();
    assert_eq!(kinds, vec!["motion", "doorbell", "vehicle"]);
}

/// Mounts one alarm-list reply; the request must carry `stype=92` as pyEzvizApi sends.
async fn alarm_server(body: Value) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v3/unifiedmsg/list"))
        .and(query_param("stype", "92"))
        .respond_with(reply(body))
        .expect(1)
        .mount(&server)
        .await;
    server
}

#[tokio::test]
async fn alarms_read_the_pyezvizapi_message_shape() {
    let server = alarm_server(json!({
        "meta": {"code": 200, "message": "ok"},
        "page": {"hasNext": false},
        "message": [
            {"msgId": "m9", "deviceSerial": "FAKE0001", "time": 1_735_725_600_000_i64,
             "subType": "2701", "ext": {"alarmType": "10002",
             "pics": "https://example.invalid/a.jpg;https://example.invalid/b.jpg"},
             "title": "Motion detected"},
            {"msgId": "m8", "deviceSerial": "FAKE0002", "time": "1735725000000",
             "subType": "9904", "pic": "https://example.invalid/p.jpg"},
            {"msgId": "m7", "deviceSerial": "FAKE0002", "time": "not a time"}
        ]
    }))
    .await;
    let got = api(&server).alarms(&session(), None).await.unwrap();
    let rows: Vec<_> = got
        .iter()
        .map(|a| {
            (
                a.id.as_str(),
                a.raw_kind.as_str(),
                a.at.as_str(),
                a.pic_url.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        rows,
        vec![
            (
                "m9",
                "10002",
                "2025-01-01T10:00:00Z",
                Some("https://example.invalid/a.jpg")
            ),
            (
                "m8",
                "9904",
                "2025-01-01T09:50:00Z",
                Some("https://example.invalid/p.jpg")
            ),
        ]
    );
}

#[tokio::test]
async fn alarms_read_messages_and_result_code_shapes() {
    let server = alarm_server(json!({
        "resultCode": "0",
        "messages": [
            {"msgId": "m1", "deviceSerial": "FAKE0001", "time": 1_735_725_600,
             "ext": "{\"alarmType\":10002,\"pics\":\"https://example.invalid/x.jpg\"}"}
        ]
    }))
    .await;
    let got = api(&server).alarms(&session(), None).await.unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].raw_kind, "10002");
    assert_eq!(got[0].at, "2025-01-01T10:00:00Z");
    assert_eq!(
        got[0].pic_url.as_deref(),
        Some("https://example.invalid/x.jpg")
    );
}

#[tokio::test]
async fn alarms_map_a_gateway_error_body_to_its_status() {
    // The error shape the server sends for a request it rejects: no meta, no resultCode.
    let server = alarm_server(json!({
        "timestamp": "2025-01-01T10:00:00.000+0000", "status": 400,
        "error": "Bad Request", "message": "Required parameter missing", "path": "/v3/unifiedmsg/list"
    }))
    .await;
    let err = api(&server).alarms(&session(), None).await.err().unwrap();
    assert!(
        matches!(err, ApiError::Vendor { ref code } if code == "400"),
        "{err}"
    );
}

#[tokio::test]
async fn alarms_name_only_the_keys_of_an_unknown_shape() {
    let server = alarm_server(json!({
        "items": [{"deviceSerial": "FAKE0001"}], "token": "SECRET-TOKEN-VALUE"
    }))
    .await;
    let err = api(&server).alarms(&session(), None).await.err().unwrap();
    let text = err.to_string();
    assert!(text.contains("keys: items,token"), "{text}");
    assert!(
        !text.contains("SECRET") && !text.contains("FAKE0001"),
        "{text}"
    );
}
