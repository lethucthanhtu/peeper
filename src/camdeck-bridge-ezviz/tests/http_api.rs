//! `HttpApi` against a wiremock server. Fake credentials and fake serials only;
//! nothing here contacts an EZVIZ host.

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test code")]
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use camdeck_bridge::proto::methods::{LoginValue, SecretValue};
use camdeck_bridge_ezviz::api::fake::FAKE_CAPTCHA_PNG;
use camdeck_bridge_ezviz::api::http::{HttpApi, install_crypto_provider};
use camdeck_bridge_ezviz::api::{
    ApiError, BoxFut, CloudApi, CloudSwitch, LoginOutcome, LoginRequest, PtzAction, PtzDirection,
    Session,
};
use camdeck_bridge_ezviz::session::{Accounts, Notify};
use md5::{Digest, Md5};
use secrecy::{ExposeSecret, SecretString};
use serde_json::{Value, json};
use wiremock::matchers::{body_string_contains, header, method, path, query_param};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

const FEATURE: &str = "fake-feature-code-0001";
const PASSWORD: &str = "fake-password-9f3c";
const SESSION_ID: &str = "FAKE-SESSION-ID-aaa";
const REFRESH_ID: &str = "FAKE-REFRESH-ID-bbb";
const SMS_CODE: &str = "834512";
const ACCOUNT: &str = "user@example.com";

fn login_request(password: &str) -> LoginRequest {
    LoginRequest {
        account: ACCOUNT.to_string(),
        password: SecretString::from(password.to_string()),
        region: None,
        sms_code: None,
        image_code: None,
        feature_code: FEATURE.to_string(),
    }
}

fn session() -> Session {
    Session {
        session_id: SecretString::from(SESSION_ID.to_string()),
        refresh_session_id: SecretString::from(REFRESH_ID.to_string()),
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

fn json_reply(body: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(body)
}

async fn mount(server: &MockServer, verb: &str, route: &str, reply: ResponseTemplate) {
    Mock::given(method(verb))
        .and(path(route))
        .respond_with(reply)
        .mount(server)
        .await;
}

async fn requests(server: &MockServer) -> Vec<Request> {
    server.received_requests().await.unwrap()
}

fn body_text(request: &Request) -> String {
    String::from_utf8_lossy(&request.body).into_owned()
}

fn login_ok_body() -> Value {
    json!({
        "meta": {"code": 200},
        "loginSession": {"sessionId": SESSION_ID, "rfSessionId": REFRESH_ID},
        "loginArea": {"apiDomain": "apiifake.ezvizlife.com"}
    })
}

fn expect_err<T>(result: Result<T, ApiError>) -> ApiError {
    match result {
        Err(e) => e,
        Ok(_) => panic!("expected an error"),
    }
}

fn expect_session(outcome: Result<LoginOutcome, ApiError>) -> Session {
    match outcome.unwrap() {
        LoginOutcome::Session(s) => s,
        LoginOutcome::MfaRequired => panic!("expected a session, got MfaRequired"),
    }
}

#[tokio::test]
async fn login_success_returns_session() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v3/users/login/v5"))
        .and(header("clientType", "3"))
        .and(header("featureCode", FEATURE))
        .and(header("user-agent", "okhttp/3.12.1"))
        .and(body_string_contains(
            "password=5f4dcc3b5aa765d61d8327deb882cf99",
        ))
        .respond_with(json_reply(login_ok_body()))
        .mount(&server)
        .await;

    let s = expect_session(api(&server).login(&login_request("password")).await);

    assert_eq!(s.session_id.expose_secret(), SESSION_ID);
    assert_eq!(s.refresh_session_id.expose_secret(), REFRESH_ID);
    assert_eq!(s.api_domain, "apiifake.ezvizlife.com");
    assert_eq!(s.feature_code, FEATURE);

    let sent = requests(&server).await;
    assert_eq!(sent.len(), 1);
    let body = body_text(&sent[0]);
    assert!(
        !body.contains("password=password"),
        "plain password must not be sent"
    );
    assert!(body.contains("account=user%40example.com"));
    assert!(body.contains("msgType=0"));
    assert!(body.contains("cuName=SGFzc2lv"));
    assert!(!body.contains("smsCode"));
}

#[tokio::test]
async fn login_mfa_required() {
    let server = MockServer::start().await;
    mount(
        &server,
        "POST",
        "/v3/users/login/v5",
        json_reply(meta(6002)),
    )
    .await;

    let outcome = api(&server).login(&login_request(PASSWORD)).await.unwrap();

    assert!(matches!(outcome, LoginOutcome::MfaRequired));
}

#[tokio::test]
async fn login_with_code_sends_it_and_wrong_code_maps_to_mfa_wrong() {
    let server = MockServer::start().await;
    mount(
        &server,
        "POST",
        "/v3/users/login/v5",
        json_reply(meta(1011)),
    )
    .await;
    let mut req = login_request(PASSWORD);
    req.sms_code = Some(SecretString::from(SMS_CODE.to_string()));

    let err = expect_err(api(&server).login(&req).await);

    assert!(matches!(err, ApiError::MfaWrong));
    let body = body_text(&requests(&server).await[0]);
    assert!(body.contains(&format!("smsCode={SMS_CODE}")));
    assert!(body.contains("bizType=TERMINAL_BIND"));
    assert!(body.contains("msgType=3"));
}

#[tokio::test]
async fn login_wrong_password_maps_to_auth() {
    for code in [1013, 1014, 1226] {
        let server = MockServer::start().await;
        mount(
            &server,
            "POST",
            "/v3/users/login/v5",
            json_reply(meta(code)),
        )
        .await;

        let err = expect_err(api(&server).login(&login_request(PASSWORD)).await);

        assert!(matches!(err, ApiError::Auth), "code {code}");
    }
}

#[tokio::test]
async fn login_throttle_and_unknown_codes() {
    let server = MockServer::start().await;
    mount(
        &server,
        "POST",
        "/v3/users/login/v5",
        json_reply(meta(1400)),
    )
    .await;
    let err = expect_err(api(&server).login(&login_request(PASSWORD)).await);
    assert!(matches!(err, ApiError::RateLimited));

    let server = MockServer::start().await;
    mount(
        &server,
        "POST",
        "/v3/users/login/v5",
        json_reply(meta(1999)),
    )
    .await;
    let err = expect_err(api(&server).login(&login_request(PASSWORD)).await);
    assert!(matches!(err, ApiError::Vendor { code } if code == "1999"));
}

#[tokio::test]
async fn login_follows_region_redirect() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v3/users/login/v5"))
        .respond_with(json_reply(json!({
            "meta": {"code": 1100},
            "loginArea": {"apiDomain": "apiisg.ezvizlife.com"}
        })))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    mount(
        &server,
        "POST",
        "/v3/users/login/v5",
        json_reply(login_ok_body()),
    )
    .await;

    let s = expect_session(api(&server).login(&login_request(PASSWORD)).await);

    assert_eq!(s.api_domain, "apiifake.ezvizlife.com");
    assert_eq!(requests(&server).await.len(), 2);
}

#[tokio::test]
async fn login_gives_up_after_three_redirects() {
    let server = MockServer::start().await;
    mount(
        &server,
        "POST",
        "/v3/users/login/v5",
        json_reply(json!({
            "meta": {"code": 1100},
            "loginArea": {"apiDomain": "apiisg.ezvizlife.com"}
        })),
    )
    .await;

    let err = expect_err(api(&server).login(&login_request(PASSWORD)).await);

    assert!(matches!(err, ApiError::Protocol(_)));
    assert_eq!(requests(&server).await.len(), 3);
}

#[tokio::test]
async fn login_rejects_redirect_to_a_foreign_host() {
    let server = MockServer::start().await;
    mount(
        &server,
        "POST",
        "/v3/users/login/v5",
        json_reply(json!({
            "meta": {"code": 1100},
            "loginArea": {"apiDomain": "evil.example.com"}
        })),
    )
    .await;

    let err = expect_err(api(&server).login(&login_request(PASSWORD)).await);

    assert!(matches!(err, ApiError::Protocol(_)));
    assert_eq!(requests(&server).await.len(), 1);
}

#[tokio::test]
async fn login_rejects_a_session_for_a_foreign_host() {
    let server = MockServer::start().await;
    mount(
        &server,
        "POST",
        "/v3/users/login/v5",
        json_reply(json!({
            "meta": {"code": 200},
            "loginSession": {"sessionId": SESSION_ID, "rfSessionId": REFRESH_ID},
            "loginArea": {"apiDomain": "apiieu.ezvizlife.com.evil.example"}
        })),
    )
    .await;

    let err = expect_err(api(&server).login(&login_request(PASSWORD)).await);

    assert!(matches!(err, ApiError::Protocol(_)));
}

#[tokio::test]
async fn login_without_session_is_a_protocol_error() {
    let server = MockServer::start().await;
    mount(&server, "POST", "/v3/users/login/v5", json_reply(meta(200))).await;

    let err = expect_err(api(&server).login(&login_request(PASSWORD)).await);

    assert!(matches!(err, ApiError::Protocol(_)));
}

#[tokio::test]
async fn send_mfa_code_posts_account() {
    let server = MockServer::start().await;
    mount(
        &server,
        "POST",
        "/v3/sms/nologin/checkcode",
        json_reply(meta(200)),
    )
    .await;

    api(&server)
        .send_mfa_code(&login_request(PASSWORD))
        .await
        .unwrap();

    let sent = requests(&server).await;
    assert_eq!(sent.len(), 1);
    let body = body_text(&sent[0]);
    assert!(body.contains("from=user%40example.com"));
    assert!(body.contains("bizType=TERMINAL_BIND"));
    assert!(!body.contains("password"));
}

#[tokio::test]
async fn send_mfa_code_maps_throttle_and_vendor_codes() {
    let server = MockServer::start().await;
    mount(
        &server,
        "POST",
        "/v3/sms/nologin/checkcode",
        json_reply(meta(1026)),
    )
    .await;
    let err = expect_err(api(&server).send_mfa_code(&login_request(PASSWORD)).await);
    assert!(matches!(err, ApiError::RateLimited));

    let server = MockServer::start().await;
    mount(
        &server,
        "POST",
        "/v3/sms/nologin/checkcode",
        json_reply(meta(1015)),
    )
    .await;
    let err = expect_err(api(&server).send_mfa_code(&login_request(PASSWORD)).await);
    assert!(matches!(err, ApiError::Vendor { .. }));
}

#[tokio::test]
async fn refresh_returns_new_session() {
    let server = MockServer::start().await;
    Mock::given(method("PUT"))
        .and(path("/v3/apigateway/login"))
        .and(header("sessionId", SESSION_ID))
        .respond_with(json_reply(json!({
            "meta": {"code": 200},
            "sessionInfo": {"sessionId": "FAKE-NEW-SESSION", "refreshSessionId": "FAKE-NEW-REFRESH"}
        })))
        .mount(&server)
        .await;

    let s = api(&server).refresh(&session()).await.unwrap();

    assert_eq!(s.session_id.expose_secret(), "FAKE-NEW-SESSION");
    assert_eq!(s.refresh_session_id.expose_secret(), "FAKE-NEW-REFRESH");
    assert_eq!(s.api_domain, "apitest.ezvizlife.com");
    assert_eq!(s.feature_code, FEATURE);
    let body = body_text(&requests(&server).await[0]);
    assert!(body.contains(&format!("refreshSessionId={REFRESH_ID}")));
    assert!(body.contains(&format!("featureCode={FEATURE}")));
}

#[tokio::test]
async fn refresh_keeps_old_refresh_id_when_not_repeated() {
    let server = MockServer::start().await;
    mount(
        &server,
        "PUT",
        "/v3/apigateway/login",
        json_reply(
            json!({"meta": {"code": 200}, "sessionInfo": {"sessionId": "FAKE-NEW-SESSION"}}),
        ),
    )
    .await;

    let s = api(&server).refresh(&session()).await.unwrap();

    assert_eq!(s.refresh_session_id.expose_secret(), REFRESH_ID);
}

#[tokio::test]
async fn refresh_rejection_maps_to_auth() {
    let server = MockServer::start().await;
    mount(
        &server,
        "PUT",
        "/v3/apigateway/login",
        json_reply(meta(403)),
    )
    .await;
    let err = expect_err(api(&server).refresh(&session()).await);
    assert!(matches!(err, ApiError::Auth));

    let server = MockServer::start().await;
    mount(
        &server,
        "PUT",
        "/v3/apigateway/login",
        ResponseTemplate::new(401),
    )
    .await;
    let err = expect_err(api(&server).refresh(&session()).await);
    assert!(matches!(err, ApiError::Auth));
}

#[tokio::test]
async fn logout_sends_session_and_treats_expired_as_done() {
    let server = MockServer::start().await;
    Mock::given(method("DELETE"))
        .and(path("/v3/users/logout/v2"))
        .and(header("sessionId", SESSION_ID))
        .respond_with(json_reply(meta(200)))
        .mount(&server)
        .await;
    api(&server).logout(&session()).await.unwrap();
    assert_eq!(requests(&server).await.len(), 1);

    let server = MockServer::start().await;
    mount(
        &server,
        "DELETE",
        "/v3/users/logout/v2",
        ResponseTemplate::new(401),
    )
    .await;
    api(&server).logout(&session()).await.unwrap();
}

#[tokio::test]
async fn expired_session_maps_to_session_expired() {
    let server = MockServer::start().await;
    mount(
        &server,
        "GET",
        "/v3/userdevices/v1/resources/pagelist",
        ResponseTemplate::new(401),
    )
    .await;
    let err = expect_err(api(&server).devices(&session()).await);
    assert!(matches!(err, ApiError::SessionExpired));

    for code in [401, 403] {
        let server = MockServer::start().await;
        mount(
            &server,
            "PUT",
            "/v3/devices/FAKE0001/ptzControl",
            json_reply(meta(code)),
        )
        .await;
        let err = expect_err(
            api(&server)
                .ptz(
                    &session(),
                    "FAKE0001",
                    PtzDirection::Left,
                    PtzAction::Start,
                    3,
                )
                .await,
        );
        assert!(matches!(err, ApiError::SessionExpired), "code {code}");
    }
}

#[tokio::test]
async fn devices_parse_serial_ptz_and_local_ip() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v3/userdevices/v1/resources/pagelist"))
        .and(header("sessionId", SESSION_ID))
        .and(query_param("groupId", "-1"))
        .and(query_param("limit", "30"))
        .and(query_param("offset", "0"))
        .and(query_param(
            "filter",
            "CONNECTION,STATUS,SWITCH,WIFI,FEATURE_INFO,CLOUD",
        ))
        .respond_with(json_reply(json!({
            "meta": {"code": 200},
            "page": {"hasNext": false},
            "deviceInfos": [
                {"deviceSerial": "FAKE0001", "name": "Living room", "version": "V5.3.9",
                 "status": 1, "deviceType": "CS-FAKE-H8c", "deviceSubCategory": "H8c-sub",
                 "supportExt": "{\"154\":\"1\",\"7\":\"0\",\"214\":\"1\",\"37\":\"1\"}"},
                {"deviceSerial": "FAKE0002", "name": "Door", "version": "V1.0",
                 "status": 0, "deviceSubCategory": "FAKE-DB1",
                 "supportExt": {"7": "1"}},
                {"deviceSerial": "FAKE0003", "status": "1", "supportExt": "{\"30\":1}"},
                {"name": "no serial"}
            ],
            "WIFI": {"FAKE0001": {"address": "192.168.1.50"}, "FAKE0002": {"address": "0.0.0.0"}},
            "CONNECTION": {"FAKE0002": {"localIp": "192.168.1.51"}, "FAKE0003": {"localIp": "0.0.0.0"}},
            "SWITCH": {"FAKE0001": [{"type": 7, "enable": 1}, {"type": 650, "enable": "0"}]}
        })))
        .mount(&server)
        .await;

    let devices = api(&server).devices(&session()).await.unwrap();

    assert_eq!(devices.len(), 3);
    let d = &devices[0];
    assert_eq!(d.serial, "FAKE0001");
    assert_eq!(d.name, "Living room");
    assert_eq!(d.model.as_deref(), Some("CS-FAKE-H8c"));
    assert_eq!(d.firmware.as_deref(), Some("V5.3.9"));
    assert!(d.online && d.ptz && !d.presets);
    assert_eq!(d.local_ip.as_deref(), Some("192.168.1.50"));
    assert_eq!(
        d.controls.switches,
        vec![
            CloudSwitch { kind: 7, on: true },
            CloudSwitch {
                kind: 650,
                on: false
            }
        ]
    );
    assert!(d.controls.siren && d.controls.image_flip && !d.controls.alarm_light);

    let d = &devices[1];
    assert_eq!(d.serial, "FAKE0002");
    assert_eq!(d.model.as_deref(), Some("FAKE-DB1"));
    assert!(!d.online && !d.ptz);
    assert_eq!(d.local_ip.as_deref(), Some("192.168.1.51"));
    assert!(d.controls.switches.is_empty() && d.controls.siren && !d.controls.image_flip);

    let d = &devices[2];
    assert_eq!(d.serial, "FAKE0003");
    assert_eq!(d.name, "FAKE0003");
    assert_eq!(d.model, None);
    assert_eq!(d.firmware, None);
    assert!(d.online && d.ptz);
    assert_eq!(d.local_ip, None);
}

#[tokio::test]
async fn devices_follow_paging() {
    let server = MockServer::start().await;
    for (offset, serial, has_next) in [("0", "FAKE0001", true), ("30", "FAKE0002", false)] {
        Mock::given(method("GET"))
            .and(path("/v3/userdevices/v1/resources/pagelist"))
            .and(query_param("offset", offset))
            .respond_with(json_reply(json!({
                "meta": {"code": 200},
                "page": {"hasNext": has_next},
                "deviceInfos": [{"deviceSerial": serial, "name": serial, "status": 1}]
            })))
            .mount(&server)
            .await;
    }

    let devices = api(&server).devices(&session()).await.unwrap();

    let serials: Vec<&str> = devices.iter().map(|d| d.serial.as_str()).collect();
    assert_eq!(serials, ["FAKE0001", "FAKE0002"]);
}

#[tokio::test]
async fn devices_stop_at_the_page_cap() {
    let server = MockServer::start().await;
    mount(
        &server,
        "GET",
        "/v3/userdevices/v1/resources/pagelist",
        json_reply(json!({"meta": {"code": 200}, "page": {"hasNext": true}, "deviceInfos": []})),
    )
    .await;

    let err = expect_err(api(&server).devices(&session()).await);

    assert!(matches!(err, ApiError::Protocol(_)));
    assert_eq!(requests(&server).await.len(), 50);
}

/// A JSON reply past the API cap is refused instead of buffered whole.
#[tokio::test]
async fn json_reply_over_the_api_cap_is_refused() {
    let server = MockServer::start().await;
    let pad = "a".repeat((4 << 20) + 1);
    mount(
        &server,
        "GET",
        "/v3/userdevices/v1/resources/pagelist",
        json_reply(json!({
            "meta": {"code": 200},
            "page": {"hasNext": false},
            "deviceInfos": [],
            "pad": pad
        })),
    )
    .await;

    let err = expect_err(api(&server).devices(&session()).await);

    assert!(matches!(err, ApiError::Protocol(_)), "{err:?}");
}

#[tokio::test]
async fn session_with_a_foreign_api_domain_sends_nothing() {
    let server = MockServer::start().await;
    let mut s = session();
    s.api_domain = "evil.example.com".to_string();

    let err = expect_err(api(&server).devices(&s).await);

    assert!(matches!(err, ApiError::Protocol(_)));
    assert!(requests(&server).await.is_empty());
}

#[tokio::test]
async fn ptz_start_and_stop_send_direction_and_speed() {
    let server = MockServer::start().await;
    Mock::given(method("PUT"))
        .and(path("/v3/devices/FAKE0001/ptzControl"))
        .and(header("sessionId", SESSION_ID))
        .respond_with(json_reply(meta(200)))
        .mount(&server)
        .await;
    let api = api(&server);

    api.ptz(
        &session(),
        "FAKE0001",
        PtzDirection::Left,
        PtzAction::Start,
        4,
    )
    .await
    .unwrap();
    api.ptz(
        &session(),
        "FAKE0001",
        PtzDirection::Left,
        PtzAction::Stop,
        4,
    )
    .await
    .unwrap();
    api.ptz(
        &session(),
        "FAKE0001",
        PtzDirection::Up,
        PtzAction::Start,
        99,
    )
    .await
    .unwrap();

    let sent = requests(&server).await;
    assert_eq!(sent.len(), 3);
    let start = body_text(&sent[0]);
    assert!(start.contains("command=LEFT"));
    assert!(start.contains("action=START"));
    assert!(start.contains("speed=4"));
    assert!(start.contains("channelNo=1"));
    assert!(start.contains("serial=FAKE0001"));
    assert!(start.contains("uuid="));
    let stop = body_text(&sent[1]);
    assert!(stop.contains("command=LEFT") && stop.contains("action=STOP"));
    assert_ne!(
        start.split("uuid=").nth(1),
        stop.split("uuid=").nth(1),
        "every call carries a fresh uuid"
    );
    let fast = body_text(&sent[2]);
    assert!(
        fast.contains("command=UP") && fast.contains("speed=10"),
        "speed is clamped"
    );
}

#[tokio::test]
async fn ptz_rejects_a_serial_that_is_not_an_identifier() {
    let server = MockServer::start().await;

    let err = expect_err(
        api(&server)
            .ptz(
                &session(),
                "../users",
                PtzDirection::Up,
                PtzAction::Start,
                3,
            )
            .await,
    );

    assert!(matches!(err, ApiError::Protocol(_)));
    assert!(requests(&server).await.is_empty());
}

#[tokio::test]
async fn ptz_unreachable_device_maps_to_device_offline() {
    let server = MockServer::start().await;
    mount(
        &server,
        "PUT",
        "/v3/devices/FAKE0001/ptzControl",
        json_reply(meta(2009)),
    )
    .await;

    let err = expect_err(
        api(&server)
            .ptz(
                &session(),
                "FAKE0001",
                PtzDirection::Down,
                PtzAction::Start,
                3,
            )
            .await,
    );

    assert!(matches!(err, ApiError::DeviceOffline));
}

#[tokio::test]
async fn presets_are_not_supported_and_send_nothing() {
    let server = MockServer::start().await;
    let api = api(&server);

    let err = expect_err(api.presets(&session(), "FAKE0001").await);
    assert!(matches!(err, ApiError::NotSupported));
    let err = expect_err(api.goto_preset(&session(), "FAKE0001", 1).await);
    assert!(matches!(err, ApiError::NotSupported));
    let err = expect_err(api.set_preset(&session(), "FAKE0001", Some("Porch")).await);
    assert!(matches!(err, ApiError::NotSupported));
    let err = expect_err(api.rename_preset(&session(), "FAKE0001", 1, "Gate").await);
    assert!(matches!(err, ApiError::NotSupported));
    let err = expect_err(api.remove_preset(&session(), "FAKE0001", 1).await);
    assert!(matches!(err, ApiError::NotSupported));

    assert!(requests(&server).await.is_empty());
}

#[tokio::test]
async fn rate_limit_maps_to_rate_limited() {
    let server = MockServer::start().await;
    mount(
        &server,
        "POST",
        "/v3/users/login/v5",
        ResponseTemplate::new(429),
    )
    .await;

    let err = expect_err(api(&server).login(&login_request(PASSWORD)).await);

    assert!(matches!(err, ApiError::RateLimited));
}

#[tokio::test]
async fn server_timeout_maps_to_timeout() {
    let server = MockServer::start().await;
    mount(
        &server,
        "POST",
        "/v3/users/login/v5",
        json_reply(login_ok_body()).set_delay(Duration::from_secs(3)),
    )
    .await;
    install_crypto_provider();
    let api =
        HttpApi::with_base_url_and_timeout(&server.uri(), Duration::from_millis(200)).unwrap();

    let err = expect_err(api.login(&login_request(PASSWORD)).await);

    assert!(matches!(err, ApiError::Timeout));
}

fn closed_port_url() -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    format!("http://127.0.0.1:{port}")
}

#[tokio::test]
async fn connection_refused_maps_to_offline_without_url() {
    install_crypto_provider();
    let api = HttpApi::with_base_url(&closed_port_url()).unwrap();

    let err = expect_err(api.login(&login_request(PASSWORD)).await);

    assert!(matches!(&err, ApiError::Offline(m) if m == "connection failed"));
}

#[tokio::test]
async fn non_json_answer_is_a_protocol_error() {
    let server = MockServer::start().await;
    mount(
        &server,
        "POST",
        "/v3/users/login/v5",
        ResponseTemplate::new(200).set_body_string("<html>gateway</html>"),
    )
    .await;

    let err = expect_err(api(&server).login(&login_request(PASSWORD)).await);

    assert!(matches!(err, ApiError::Protocol(_)));
}

#[tokio::test]
async fn errors_do_not_leak_secret() {
    let md5_of_password: String = Md5::digest(PASSWORD.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    // A hostile or buggy server that echoes every secret back in its body.
    let echo = format!(
        "password={PASSWORD} md5={md5_of_password} sid={SESSION_ID} rf={REFRESH_ID} code={SMS_CODE}"
    );

    let server = MockServer::start().await;
    mount(
        &server,
        "POST",
        "/v3/users/login/v5",
        ResponseTemplate::new(500).set_body_string(echo.clone()),
    )
    .await;
    mount(
        &server,
        "POST",
        "/v3/sms/nologin/checkcode",
        json_reply(meta(1015)),
    )
    .await;
    mount(
        &server,
        "PUT",
        "/v3/apigateway/login",
        ResponseTemplate::new(429),
    )
    .await;
    mount(
        &server,
        "GET",
        "/v3/userdevices/v1/resources/pagelist",
        ResponseTemplate::new(401).set_body_string(echo.clone()),
    )
    .await;
    mount(
        &server,
        "PUT",
        "/v3/devices/FAKE0001/ptzControl",
        ResponseTemplate::new(502).set_body_string(echo.clone()),
    )
    .await;

    let api = api(&server);
    let mut req = login_request(PASSWORD);
    req.sms_code = Some(SecretString::from(SMS_CODE.to_string()));
    let mut errors = vec![
        expect_err(api.login(&req).await),
        expect_err(api.send_mfa_code(&req).await),
        expect_err(api.refresh(&session()).await),
        expect_err(api.devices(&session()).await),
        expect_err(
            api.ptz(
                &session(),
                "FAKE0001",
                PtzDirection::Up,
                PtzAction::Start,
                3,
            )
            .await,
        ),
    ];

    install_crypto_provider();
    let offline = HttpApi::with_base_url(&closed_port_url()).unwrap();
    errors.push(expect_err(offline.login(&req).await));
    let slow_server = MockServer::start().await;
    mount(
        &slow_server,
        "POST",
        "/v3/users/login/v5",
        json_reply(login_ok_body()).set_delay(Duration::from_secs(3)),
    )
    .await;
    let slow =
        HttpApi::with_base_url_and_timeout(&slow_server.uri(), Duration::from_millis(200)).unwrap();
    errors.push(expect_err(slow.login(&req).await));

    assert_eq!(errors.len(), 7);
    let forbidden = [
        PASSWORD,
        md5_of_password.as_str(),
        SESSION_ID,
        REFRESH_ID,
        SMS_CODE,
        "127.0.0.1",
        "http://",
        "password=",
    ];
    for e in &errors {
        for text in [format!("{e}"), format!("{e:?}")] {
            for secret in forbidden {
                assert!(
                    !text.contains(secret),
                    "error text leaks {secret:?}: {text}"
                );
            }
        }
    }
}

#[test]
fn production_client_builds_with_the_ring_provider() {
    install_crypto_provider();
    install_crypto_provider();
    HttpApi::new().unwrap();
}

const IMAGE_ANSWER: &str = "7K4P";

fn png_reply() -> ResponseTemplate {
    ResponseTemplate::new(200)
        .insert_header("content-type", "image/png")
        .set_body_bytes(FAKE_CAPTCHA_PNG.to_vec())
}

fn with_image_code(code: &str) -> LoginRequest {
    LoginRequest {
        image_code: Some(SecretString::from(code.to_string())),
        ..login_request(PASSWORD)
    }
}

#[tokio::test]
async fn send_mfa_code_1141_maps_to_captcha_required() {
    let server = MockServer::start().await;
    mount(
        &server,
        "POST",
        "/v3/sms/nologin/checkcode",
        json_reply(meta(1141)),
    )
    .await;
    let err = expect_err(api(&server).send_mfa_code(&login_request(PASSWORD)).await);
    assert!(matches!(err, ApiError::CaptchaRequired));
}

#[tokio::test]
async fn captcha_fetches_the_image_for_account_and_feature_code() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v3/captcha"))
        .and(query_param("account", ACCOUNT))
        .and(query_param("featureCode", FEATURE))
        .respond_with(png_reply())
        .mount(&server)
        .await;

    let image = api(&server)
        .captcha(&login_request(PASSWORD))
        .await
        .unwrap();

    assert_eq!(image.mime, "image/png");
    assert_eq!(image.bytes, FAKE_CAPTCHA_PNG);
    let sent = requests(&server).await;
    assert!(sent[0].body.is_empty());
    assert!(!sent[0].url.as_str().contains(PASSWORD));
}

#[tokio::test]
async fn captcha_json_error_maps_to_the_vendor_code() {
    let server = MockServer::start().await;
    mount(&server, "GET", "/v3/captcha", json_reply(meta(1043))).await;
    let err = expect_err(api(&server).captcha(&login_request(PASSWORD)).await);
    assert!(matches!(err, ApiError::RateLimited));

    let server = MockServer::start().await;
    mount(&server, "GET", "/v3/captcha", json_reply(meta(200))).await;
    let err = expect_err(api(&server).captcha(&login_request(PASSWORD)).await);
    assert!(matches!(err, ApiError::Protocol(_)));
}

/// A PNG signature padded with zeros to `len` bytes.
fn padded_png(len: usize) -> Vec<u8> {
    let mut body = FAKE_CAPTCHA_PNG[..8].to_vec();
    body.resize(len, 0);
    body
}

#[tokio::test]
async fn captcha_over_one_mib_is_refused_and_at_the_cap_is_kept() {
    let server = MockServer::start().await;
    mount(
        &server,
        "GET",
        "/v3/captcha",
        ResponseTemplate::new(200).set_body_bytes(padded_png((1 << 20) + 1)),
    )
    .await;
    let err = expect_err(api(&server).captcha(&login_request(PASSWORD)).await);
    assert!(matches!(err, ApiError::Protocol(_)), "{err:?}");

    let server = MockServer::start().await;
    mount(
        &server,
        "GET",
        "/v3/captcha",
        ResponseTemplate::new(200).set_body_bytes(padded_png(1 << 20)),
    )
    .await;
    let image = api(&server)
        .captcha(&login_request(PASSWORD))
        .await
        .unwrap();
    assert_eq!(image.bytes.len(), 1 << 20);
}

/// A chunked reply has no Content-Length, so the cap must hold while the body streams.
#[tokio::test]
async fn chunked_captcha_over_one_mib_is_refused_while_streaming() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let mut head = Vec::new();
        let mut buf = [0u8; 1024];
        while !head.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = sock.read(&mut buf).await.unwrap();
            assert!(n > 0, "client closed early");
            head.extend_from_slice(&buf[..n]);
        }
        let header =
            "HTTP/1.1 200 OK\r\ncontent-type: image/png\r\ntransfer-encoding: chunked\r\n\r\n";
        sock.write_all(header.as_bytes()).await.unwrap();
        let chunk = padded_png(64 * 1024);
        // Twice the cap; the client should hang up long before the end.
        for _ in 0..32 {
            let frame = [format!("{:x}\r\n", chunk.len()).as_bytes(), &chunk, b"\r\n"].concat();
            if sock.write_all(&frame).await.is_err() {
                return;
            }
        }
        let _ = sock.write_all(b"0\r\n\r\n").await;
    });

    install_crypto_provider();
    let api = HttpApi::with_base_url(&format!("http://{addr}")).unwrap();
    let err = expect_err(api.captcha(&login_request(PASSWORD)).await);
    assert!(matches!(err, ApiError::Protocol(_)), "{err:?}");
    server.abort();
}

async fn mount_send_code_with_image(server: &MockServer) {
    Mock::given(method("POST"))
        .and(path("/v3/users/checkcode/mt/unlogin/v5"))
        .and(body_string_contains("imageCode=7K4P"))
        .respond_with(json_reply(meta(200)))
        .with_priority(1)
        .mount(server)
        .await;
    mount(
        server,
        "POST",
        "/v3/users/checkcode/mt/unlogin/v5",
        json_reply(meta(1101)),
    )
    .await;
}

#[tokio::test]
async fn send_mfa_code_with_image_code_uses_the_v5_endpoint() {
    let server = MockServer::start().await;
    mount_send_code_with_image(&server).await;

    let err = expect_err(api(&server).send_mfa_code(&with_image_code("WRONG")).await);
    assert!(matches!(err, ApiError::CaptchaRequired));
    api(&server)
        .send_mfa_code(&with_image_code(IMAGE_ANSWER))
        .await
        .unwrap();

    let sent = requests(&server).await;
    let body = body_text(&sent[1]);
    assert!(body.contains("from=user%40example.com"));
    assert!(body.contains("bizType=TERMINAL_BIND"));
    assert!(body.contains("msgType=3"));
    assert!(!body.contains("password"));
}

#[tokio::test]
async fn login_with_image_code_sends_it_and_1015_maps_to_captcha_required() {
    let server = MockServer::start().await;
    mount(
        &server,
        "POST",
        "/v3/users/login/v5",
        json_reply(meta(1015)),
    )
    .await;
    let err = expect_err(api(&server).login(&with_image_code(IMAGE_ANSWER)).await);
    assert!(matches!(err, ApiError::CaptchaRequired));
    assert!(body_text(&requests(&server).await[0]).contains("imageCode=7K4P"));
}

struct NoNotify;

impl Notify for NoNotify {
    fn notify<'a>(&'a self, _method: &'static str, _params: Value) -> BoxFut<'a, ()> {
        Box::pin(async {})
    }
}

fn form(pairs: &[(&str, &str)]) -> BTreeMap<String, LoginValue> {
    pairs
        .iter()
        .map(|(k, v)| {
            let value = if *k == "account" {
                LoginValue::Text((*v).to_string())
            } else {
                LoginValue::Secret(SecretValue {
                    secret: (*v).to_string(),
                })
            };
            ((*k).to_string(), value)
        })
        .collect()
}

fn assert_captcha_step(step: &Value) {
    assert_eq!(step["step"], "user_input");
    let field = &step["fields"][0];
    assert_eq!(field["kind"], "captcha");
    assert_eq!(field["image"]["mime"], "image/png");
    assert!(!field["image"]["data"].as_str().unwrap().is_empty());
}

/// The whole sign-in against a scripted cloud: the code request needs an image
/// challenge, a wrong answer brings a new image, the right one sends the code.
#[tokio::test]
async fn sign_in_answers_the_image_challenge_before_the_code_is_sent() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v3/users/login/v5"))
        .and(body_string_contains(format!("smsCode={SMS_CODE}")))
        .respond_with(json_reply(login_ok_body()))
        .with_priority(1)
        .mount(&server)
        .await;
    mount(
        &server,
        "POST",
        "/v3/users/login/v5",
        json_reply(meta(6002)),
    )
    .await;
    mount(
        &server,
        "POST",
        "/v3/sms/nologin/checkcode",
        json_reply(meta(1141)),
    )
    .await;
    mount(&server, "GET", "/v3/captcha", png_reply()).await;
    mount_send_code_with_image(&server).await;

    let accounts = Accounts::new(Arc::new(api(&server)), Arc::new(NoNotify));
    let start = accounts.login_start();
    let id = start["loginId"].as_str().unwrap().to_string();

    let step = accounts
        .login_submit(&id, &form(&[("account", ACCOUNT), ("password", PASSWORD)]))
        .await
        .unwrap();
    assert_captcha_step(&step);
    assert_eq!(step["error"], Value::Null);

    let wrong = accounts
        .login_submit(&id, &form(&[("imageCode", "WRONG")]))
        .await
        .unwrap();
    assert_captcha_step(&wrong);
    assert!(wrong["error"].is_string());

    let code_form = accounts
        .login_submit(&id, &form(&[("imageCode", IMAGE_ANSWER)]))
        .await
        .unwrap();
    assert_eq!(code_form["fields"][0]["name"], "smsCode");

    let done = accounts
        .login_submit(&id, &form(&[("smsCode", SMS_CODE)]))
        .await
        .unwrap();
    assert_eq!(done["step"], "complete");

    let sent = requests(&server).await;
    let fetches = sent
        .iter()
        .filter(|r| r.url.path() == "/v3/captcha")
        .count();
    assert_eq!(fetches, 2);
    assert!(!body_text(sent.last().unwrap()).contains("imageCode"));
}

/// The cloud PTZ path a LAN camera falls back to, with the real HTTP client: sign in,
/// list devices, then a move and a stop through the controller reach `ptzControl` with
/// the session id, the direction and a matching stop.
#[tokio::test]
async fn cloud_ptz_through_accounts_reaches_ptz_control() {
    use camdeck_bridge_ezviz::ptz::{PtzController, plan};

    let server = MockServer::start().await;
    mount(
        &server,
        "POST",
        "/v3/users/login/v5",
        json_reply(login_ok_body()),
    )
    .await;
    mount(
        &server,
        "GET",
        "/v3/userdevices/v1/resources/pagelist",
        json_reply(json!({
            "meta": {"code": 200},
            "page": {"hasNext": false},
            "deviceInfos": [{"deviceSerial": "FAKE0001", "name": "Yard", "status": 1,
                             "supportExt": "{\"154\":\"1\"}"}]
        })),
    )
    .await;
    Mock::given(method("PUT"))
        .and(path("/v3/devices/FAKE0001/ptzControl"))
        .and(header("sessionId", SESSION_ID))
        .respond_with(json_reply(meta(200)))
        .mount(&server)
        .await;

    let accounts = Accounts::new(Arc::new(api(&server)), Arc::new(NoNotify));
    let id = accounts.login_start()["loginId"]
        .as_str()
        .unwrap()
        .to_string();
    let done = accounts
        .login_submit(&id, &form(&[("account", ACCOUNT), ("password", PASSWORD)]))
        .await
        .unwrap();
    assert_eq!(done["step"], "complete");
    // The core stores the credentials and connects the account with them.
    let account_id = done["accountId"].as_str().unwrap().to_string();
    let credentials = serde_json::from_value(done["credentials"].clone()).unwrap();
    accounts.connect(&account_id, &credentials).await;
    let devices = accounts.list_devices(None).await.unwrap();
    assert!(devices.iter().any(|d| d.capabilities.ptz.is_some()));

    let ptz = PtzController::new(accounts.clone(), None);
    let (dir, speed) = plan(0.5, 0.0).unwrap();
    ptz.move_camera("FAKE0001", dir, speed, Duration::from_secs(5))
        .await
        .unwrap();
    ptz.stop("FAKE0001").await;

    let sent: Vec<String> = requests(&server)
        .await
        .iter()
        .filter(|r| r.url.path().ends_with("/ptzControl"))
        .map(body_text)
        .collect();
    assert_eq!(sent.len(), 2, "one start and one stop: {sent:?}");
    assert!(sent[0].contains("command=RIGHT") && sent[0].contains("action=START"));
    assert!(sent[1].contains("command=RIGHT") && sent[1].contains("action=STOP"));
}
