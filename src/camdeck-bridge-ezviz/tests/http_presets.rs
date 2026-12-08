//! Cloud preset list, rename, goto and clear (`api/device/preset/*`) of `HttpApi` against a wiremock server.
//! The list is always on; rename, goto and clear are opt-in and send nothing with the gate off. Fake credentials, fake serials
//! and fake picture URLs only; nothing here contacts an EZVIZ host.

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test code")]
use camdeck_bridge_ezviz::api::http::{HttpApi, install_crypto_provider};
use camdeck_bridge_ezviz::api::{ApiError, CloudApi, CloudPreset, Session};
use camdeck_bridge_ezviz::log::{start_capture, take_captured};
use secrecy::SecretString;
use serde_json::{Value, json};
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

const FEATURE: &str = "fake-feature-code-0001";
const SESSION_ID: &str = "FAKE-SESSION-ID-aaa";
const LIST: &str = "/api/device/preset/list";
const UPDATE: &str = "/api/device/preset/update";
const CONFIG: &str = "/api/device/preset/config";
const FIXTURE: &str = include_str!("../fixtures/preset-list.json");

fn session() -> Session {
    Session {
        session_id: SecretString::from(SESSION_ID.to_string()),
        refresh_session_id: SecretString::from("FAKE-REFRESH-ID-bbb".to_string()),
        api_domain: "apitest.ezvizlife.com".to_string(),
        feature_code: FEATURE.to_string(),
    }
}

fn gated(server: &MockServer, on: bool) -> HttpApi {
    install_crypto_provider();
    HttpApi::with_base_url(&server.uri())
        .unwrap()
        .with_cloud_presets(on)
}

fn expect_err<T>(result: Result<T, ApiError>) -> ApiError {
    match result {
        Err(e) => e,
        Ok(_) => panic!("expected an error"),
    }
}

fn percent_decode(text: &str) -> String {
    let bytes = text.replace('+', " ").into_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap();
            out.push(u8::from_str_radix(hex, 16).unwrap());
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).unwrap()
}

/// The decoded `key=value` pairs of a form body, in order.
fn form(request: &Request) -> Vec<(String, String)> {
    String::from_utf8(request.body.clone())
        .unwrap()
        .split('&')
        .map(|pair| {
            let (k, v) = pair.split_once('=').unwrap();
            (percent_decode(k), percent_decode(v))
        })
        .collect()
}

fn field<'a>(fields: &'a [(String, String)], key: &str) -> &'a str {
    fields
        .iter()
        .find(|(k, _)| k == key)
        .unwrap_or_else(|| panic!("form field {key} missing"))
        .1
        .as_str()
}

async fn mount_json(server: &MockServer, route: &str, body: Value) {
    Mock::given(method("POST"))
        .and(path(route))
        .respond_with(ResponseTemplate::new(200).set_body_json(body))
        .mount(server)
        .await;
}

fn preset(index: u32, name: &str) -> CloudPreset {
    CloudPreset {
        index,
        name: name.to_string(),
    }
}

#[tokio::test]
async fn gate_off_rename_is_not_supported_and_sends_nothing_but_the_list_is_read() {
    let server = MockServer::start().await;
    mount_json(&server, LIST, serde_json::from_str(FIXTURE).unwrap()).await;
    mount_json(&server, UPDATE, json!({"resultCode": "0"})).await;
    let api = gated(&server, false);

    let err = expect_err(api.rename_preset(&session(), "FAKE00001", 1, "Gate").await);
    assert!(matches!(err, ApiError::NotSupported));
    assert!(server.received_requests().await.unwrap().is_empty());

    // The read-only list is verified live and not gated.
    assert!(
        !api.presets(&session(), "FAKE00001")
            .await
            .unwrap()
            .is_empty()
    );
    let sent = server.received_requests().await.unwrap();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].url.path(), LIST);
}

#[tokio::test]
async fn the_write_gate_is_off_unless_asked_for() {
    install_crypto_provider();
    let server = MockServer::start().await;
    let api = HttpApi::with_base_url(&server.uri()).unwrap();
    assert!(!api.cloud_presets_enabled());
    let err = expect_err(api.goto_preset(&session(), "FAKE00001", 1).await);
    assert!(matches!(err, ApiError::NotSupported));
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[test]
fn the_environment_flag_only_accepts_an_explicit_one() {
    use camdeck_bridge_ezviz::api::http::cloud_presets_flag;
    assert!(cloud_presets_flag(Some("1")));
    assert!(cloud_presets_flag(Some(" true ")));
    assert!(!cloud_presets_flag(None));
    assert!(!cloud_presets_flag(Some("")));
    assert!(!cloud_presets_flag(Some("0")));
    assert!(!cloud_presets_flag(Some("yes please")));
}

#[tokio::test]
async fn list_sends_a_form_post_with_the_session_and_reads_the_fixture() {
    let server = MockServer::start().await;
    let body: Value = serde_json::from_str(FIXTURE).unwrap();
    Mock::given(method("POST"))
        .and(path(LIST))
        .and(header("sessionId", SESSION_ID))
        .respond_with(ResponseTemplate::new(200).set_body_json(body))
        .expect(1)
        .mount(&server)
        .await;
    let api = gated(&server, true);

    let got = api.presets(&session(), "FAKE00001").await.unwrap();

    // Sorted by index; a string index is read; a missing name is the empty string.
    assert_eq!(
        got,
        vec![preset(1, "Gate"), preset(2, ""), preset(3, "Cổng trước")]
    );
    let sent = server.received_requests().await.unwrap();
    assert_eq!(sent.len(), 1);
    let fields = form(&sent[0]);
    assert_eq!(field(&fields, "sessionId"), SESSION_ID);
    assert_eq!(field(&fields, "channelNo"), "1");
    assert_eq!(field(&fields, "subSerial"), "FAKE00001");
    assert_eq!(field(&fields, "clientType"), "3");
    assert!(fields.iter().any(|(k, _)| k == "clientVersion"));
    assert!(fields.iter().all(|(k, _)| k != "name" && k != "index"));
}

#[tokio::test]
async fn list_accepts_the_known_wrappers_and_success_codes() {
    let items = json!([{"index": 4, "channelNo": 1, "deviceSerial": "FAKE00001", "name": "Yard"}]);
    let bodies = [
        json!({"resultCode": 0, "presetList": items}),
        json!({"resultCode": "0", "data": items}),
        json!({"resultCode": "0", "presets": items}),
        json!({"meta": {"code": 200}, "presets": items}),
        json!({"meta": {"code": 200}, "data": {"presetList": items}}),
        json!({"resultCode": "0", "data": {"presets": items}}),
    ];
    for body in bodies {
        let server = MockServer::start().await;
        mount_json(&server, LIST, body.clone()).await;
        let got = gated(&server, true)
            .presets(&session(), "FAKE00001")
            .await
            .unwrap_or_else(|e| panic!("{body}: {e}"));
        assert_eq!(got, vec![preset(4, "Yard")], "{body}");
    }
}

#[tokio::test]
async fn list_skips_items_without_a_usable_index_and_reads_a_null_name_as_empty() {
    let server = MockServer::start().await;
    mount_json(
        &server,
        LIST,
        json!({"resultCode": "0", "presetList": [
            {"name": "No index"},
            {"index": "x", "name": "Bad index"},
            {"index": -1, "name": "Negative"},
            "junk",
            {"index": 7, "name": null},
            {"index": 8, "name": "  Porch  "}
        ]}),
    )
    .await;
    let got = gated(&server, true)
        .presets(&session(), "FAKE00001")
        .await
        .unwrap();
    assert_eq!(got, vec![preset(7, ""), preset(8, "Porch")]);
}

#[tokio::test]
async fn list_with_no_presets_or_no_array_is_empty() {
    for body in [
        json!({"resultCode": "0", "presetList": []}),
        json!({"resultCode": "0"}),
        json!({"resultCode": "0", "presetList": null}),
    ] {
        let server = MockServer::start().await;
        mount_json(&server, LIST, body).await;
        let got = gated(&server, true)
            .presets(&session(), "FAKE00001")
            .await
            .unwrap();
        assert!(got.is_empty());
    }
}

#[tokio::test]
async fn list_maps_failures() {
    let server = MockServer::start().await;
    mount_json(
        &server,
        LIST,
        json!({"resultCode": "2009", "resultDes": "device offline"}),
    )
    .await;
    let err = expect_err(gated(&server, true).presets(&session(), "FAKE00001").await);
    assert!(matches!(err, ApiError::DeviceOffline), "{err:?}");

    for (body, want_expired) in [
        (json!({"resultCode": "-1", "resultDes": "session"}), false),
        (json!({"meta": {"code": 401}}), true),
        (json!({"resultCode": "403"}), true),
    ] {
        let server = MockServer::start().await;
        mount_json(&server, LIST, body.clone()).await;
        let err = expect_err(gated(&server, true).presets(&session(), "FAKE00001").await);
        if want_expired {
            assert!(matches!(err, ApiError::SessionExpired), "{body}: {err:?}");
        } else {
            assert!(matches!(err, ApiError::Vendor { .. }), "{body}: {err:?}");
        }
    }
}

#[tokio::test]
async fn list_http_500_and_malformed_json_are_errors_not_empty_lists() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(LIST))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;
    let err = expect_err(gated(&server, true).presets(&session(), "FAKE00001").await);
    assert!(matches!(err, ApiError::Protocol(_)), "{err:?}");

    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(LIST))
        .respond_with(ResponseTemplate::new(200).set_body_string("{\"resultCode\": \"0\", "))
        .mount(&server)
        .await;
    let err = expect_err(gated(&server, true).presets(&session(), "FAKE00001").await);
    assert!(matches!(err, ApiError::Protocol(_)), "{err:?}");
}

#[tokio::test]
async fn list_refuses_a_bad_serial_before_the_network() {
    let server = MockServer::start().await;
    let err = expect_err(gated(&server, true).presets(&session(), "../x").await);
    assert!(matches!(err, ApiError::Protocol(_)));
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn rename_posts_the_utf8_name_form_encoded() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(UPDATE))
        .and(header("sessionId", SESSION_ID))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"resultCode": "0"})))
        .expect(1)
        .mount(&server)
        .await;
    let api = gated(&server, true);

    api.rename_preset(&session(), "FAKE00001", 3, "Cổng trước")
        .await
        .unwrap();

    let sent = server.received_requests().await.unwrap();
    assert_eq!(sent.len(), 1);
    let raw = String::from_utf8(sent[0].body.clone()).unwrap();
    assert!(raw.is_ascii(), "the body is percent-encoded: {raw}");
    assert!(
        raw.contains("name=C%E1%BB%95ng+tr%C6%B0%E1%BB%9Bc"),
        "{raw}"
    );
    let fields = form(&sent[0]);
    assert_eq!(field(&fields, "name"), "Cổng trước");
    assert_eq!(field(&fields, "index"), "3");
    assert_eq!(field(&fields, "channelNo"), "1");
    assert_eq!(field(&fields, "subSerial"), "FAKE00001");
    assert_eq!(field(&fields, "sessionId"), SESSION_ID);
    assert_eq!(field(&fields, "clientType"), "3");
    // A rename never uploads a picture.
    assert_eq!(field(&fields, "filePath"), "");
}

#[tokio::test]
async fn rename_maps_failures_and_refuses_an_empty_name_before_the_network() {
    let server = MockServer::start().await;
    mount_json(
        &server,
        UPDATE,
        json!({"resultCode": "-1", "resultDes": "x"}),
    )
    .await;
    let err = expect_err(
        gated(&server, true)
            .rename_preset(&session(), "FAKE00001", 1, "Gate")
            .await,
    );
    assert!(matches!(err, ApiError::Vendor { .. }), "{err:?}");

    let server = MockServer::start().await;
    mount_json(&server, UPDATE, json!({"meta": {"code": 401}})).await;
    let err = expect_err(
        gated(&server, true)
            .rename_preset(&session(), "FAKE00001", 1, "Gate")
            .await,
    );
    assert!(matches!(err, ApiError::SessionExpired), "{err:?}");

    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(UPDATE))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;
    let err = expect_err(
        gated(&server, true)
            .rename_preset(&session(), "FAKE00001", 1, "Gate")
            .await,
    );
    assert!(matches!(err, ApiError::Protocol(_)), "{err:?}");

    let server = MockServer::start().await;
    let api = gated(&server, true);
    for name in ["", "   "] {
        let err = expect_err(api.rename_preset(&session(), "FAKE00001", 1, name).await);
        assert!(matches!(err, ApiError::Protocol(_)), "{err:?}");
    }
    let err = expect_err(api.rename_preset(&session(), "a/b", 1, "Gate").await);
    assert!(matches!(err, ApiError::Protocol(_)));
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn saving_a_new_position_stays_unsupported_even_with_the_gate_on() {
    let server = MockServer::start().await;
    let api = gated(&server, true);
    let err = expect_err(api.set_preset(&session(), "FAKE00001", Some("X")).await);
    assert!(matches!(err, ApiError::NotSupported));
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn goto_and_clear_post_the_config_form() {
    for (op, wire) in [("goto", "GOTO_PRESET"), ("clear", "CLE_PRESET")] {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path(CONFIG))
            .and(header("sessionId", SESSION_ID))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"resultCode": "0"})))
            .expect(1)
            .mount(&server)
            .await;
        let api = gated(&server, true);
        match op {
            "goto" => api.goto_preset(&session(), "FAKE00001", 4).await.unwrap(),
            _ => api.remove_preset(&session(), "FAKE00001", 4).await.unwrap(),
        }
        let sent = server.received_requests().await.unwrap();
        assert_eq!(sent.len(), 1, "{op}");
        let fields = form(&sent[0]);
        assert_eq!(field(&fields, "configPreset"), wire);
        assert_eq!(field(&fields, "index"), "4");
        assert_eq!(field(&fields, "channelNo"), "1");
        assert_eq!(field(&fields, "subSerial"), "FAKE00001");
        assert_eq!(field(&fields, "sessionId"), SESSION_ID);
        assert_eq!(field(&fields, "clientType"), "3");
        assert_eq!(field(&fields, "clientVersion"), "");
    }
}

#[tokio::test]
async fn goto_and_clear_send_nothing_with_the_gate_off_and_map_offline() {
    let server = MockServer::start().await;
    let off = gated(&server, false);
    let err = expect_err(off.goto_preset(&session(), "FAKE00001", 1).await);
    assert!(matches!(err, ApiError::NotSupported));
    let err = expect_err(off.remove_preset(&session(), "FAKE00001", 1).await);
    assert!(matches!(err, ApiError::NotSupported));
    assert!(server.received_requests().await.unwrap().is_empty());

    mount_json(&server, CONFIG, json!({"resultCode": "2009"})).await;
    let on = gated(&server, true);
    let err = expect_err(on.goto_preset(&session(), "FAKE00001", 1).await);
    assert!(matches!(err, ApiError::DeviceOffline), "{err:?}");
}

#[tokio::test]
async fn ptz_cameras_report_presets_only_with_the_gate_on() {
    let page = json!({
        "meta": {"code": 200},
        "page": {"hasNext": false},
        "deviceInfos": [
            {"deviceSerial": "FAKE00001", "name": "PT", "status": 1, "supportExt": {"154": "1"}},
            {"deviceSerial": "FAKE00002", "name": "Fixed", "status": 1}
        ]
    });
    for (on, ptz_presets) in [(false, false), (true, true)] {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v3/userdevices/v1/resources/pagelist"))
            .respond_with(ResponseTemplate::new(200).set_body_json(page.clone()))
            .mount(&server)
            .await;
        let devices = gated(&server, on).devices(&session()).await.unwrap();
        let by = |serial: &str| devices.iter().find(|d| d.serial == serial).unwrap();
        assert!(by("FAKE00001").ptz, "fixture camera must be PTZ");
        assert_eq!(by("FAKE00001").presets, ptz_presets, "gate {on}");
        assert!(!by("FAKE00002").presets, "gate {on}");
    }
}

#[tokio::test]
async fn refused_calls_log_no_session_serial_name_or_picture_url() {
    // Process-global log capture: the only test in this binary that calls start_capture.
    start_capture();
    let sid = "SENTINEL-PRESET-SID-4417";
    let serial = "FAKESENT4417";
    let s = Session {
        session_id: SecretString::from(sid.to_string()),
        refresh_session_id: SecretString::from("SENTINEL-PRESET-RSID-4417".to_string()),
        api_domain: "apitest.ezvizlife.com".to_string(),
        feature_code: FEATURE.to_string(),
    };
    let server = MockServer::start().await;
    let refusal = json!({
        "resultCode": "-1",
        "resultDes": format!("bad {serial}"),
        "picUrl": "https://example.invalid/SENTINEL-PIC-4417.jpg"
    });
    mount_json(&server, LIST, refusal.clone()).await;
    mount_json(&server, UPDATE, refusal).await;
    let api = gated(&server, true);
    let name = "SENTINEL-NAME-4417";

    let e1 = expect_err(api.presets(&s, serial).await);
    let e2 = expect_err(api.rename_preset(&s, serial, 1, name).await);

    let text = take_captured().join("\n") + &format!("{e1} {e1:?} {e2} {e2:?}");
    assert!(text.contains("cloud call refused"), "{text}");
    for secret in [
        sid,
        serial,
        name,
        "SENTINEL-PIC-4417",
        "SENTINEL-PRESET-RSID",
    ] {
        assert!(!text.contains(secret), "{secret} leaked: {text}");
    }
}
