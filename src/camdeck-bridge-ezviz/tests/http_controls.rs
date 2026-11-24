//! Quick-control calls of `HttpApi` (switches, siren, flip) against a wiremock server.
//! Fake credentials and fake serials only; nothing here contacts an EZVIZ host.

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test code")]
use camdeck_bridge_ezviz::api::http::{HttpApi, install_crypto_provider};
use camdeck_bridge_ezviz::api::{ApiError, CloudApi, CloudSwitch, Session};
use secrecy::SecretString;
use serde_json::{Value, json};
use wiremock::matchers::{body_string, header, method, path, query_param};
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
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}
