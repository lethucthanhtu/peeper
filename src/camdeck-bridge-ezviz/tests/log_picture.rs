//! A failed picture fetch must say why in the bridge log: the stage, the HTTP status, the
//! content type, the size and the kind of body, never the URL, a token, the verification code
//! or a body value. The log capture is process-global, so this file holds one test.

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test code")]
use camdeck_bridge::proto::methods::SecretValue;
use camdeck_bridge_ezviz::api::http::{HttpApi, install_crypto_provider};
use camdeck_bridge_ezviz::api::{CloudApi, Session};
use camdeck_bridge_ezviz::log::{start_capture, take_captured};
use secrecy::SecretString;
use serde_json::Value;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const SESSION_ID: &str = "SENTINEL-SESSION-ID-aaa";
const TOKEN: &str = "SENTINEL-SIGNED-TOKEN-d00d";
const CODE: &str = "SENTINELCODE";
const BODY_VALUE: &str = "SENTINEL-BODY-VALUE-c41d";

fn session() -> Session {
    Session {
        session_id: SecretString::from(SESSION_ID.to_string()),
        refresh_session_id: SecretString::from("SENTINEL-REFRESH-bbb".to_string()),
        api_domain: "apitest.ezvizlife.com".to_string(),
        feature_code: "fake-feature-code-0001".to_string(),
    }
}

#[tokio::test]
async fn failed_picture_fetches_log_their_cause_without_urls_tokens_or_values() {
    start_capture();
    install_crypto_provider();
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/storage/denied.jpg"))
        .respond_with(ResponseTemplate::new(403).set_body_raw(
            format!(r#"{{"error":"{BODY_VALUE}"}}"#),
            "Application/JSON; charset=utf-8",
        ))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/storage/page.jpg"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_raw(format!("<html>{BODY_VALUE}</html>"), "text/html"),
        )
        .mount(&server)
        .await;
    let api = HttpApi::with_base_url(&server.uri()).unwrap();
    let s = session();
    let key = || {
        Some(SecretValue {
            secret: CODE.to_string(),
        })
    };

    for route in ["denied", "page"] {
        let url = format!("{}/storage/{route}.jpg?token={TOKEN}", server.uri());
        api.alarm_picture(&s, &url, key()).await.unwrap_err();
    }
    api.alarm_picture(&s, "file:///C:/Windows/win.ini", None)
        .await
        .unwrap_err();

    let lines = take_captured();
    let text = lines.join("\n");
    for secret in [
        TOKEN,
        CODE,
        BODY_VALUE,
        SESSION_ID,
        "127.0.0.1",
        "storage/denied",
        "win.ini",
    ] {
        assert!(!text.contains(secret), "{secret} leaked: {text}");
    }
    let parsed: Vec<Value> = lines
        .iter()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let failures: Vec<&Value> = parsed
        .iter()
        .filter(|v| v["msg"] == "alarm picture failed")
        .collect();
    assert_eq!(failures.len(), 3, "{text}");
    assert!(failures.iter().all(|v| v["level"] == "warn"));

    let denied = failures[0]["fields"].clone();
    assert_eq!(denied["stage"], "status");
    assert_eq!(denied["httpStatus"], 403);
    assert_eq!(denied["contentType"], "application/json");
    assert_eq!(denied["signedUrl"], true);
    assert_eq!(denied["urlKind"], "http");
    assert!(
        denied["bodyKind"]
            .as_str()
            .unwrap()
            .contains("error:string"),
        "{denied}"
    );
    let page = failures[1]["fields"].clone();
    assert_eq!(page["stage"], "decrypt");
    assert_eq!(page["httpStatus"], 200);
    assert_eq!(page["contentType"], "text/html");
    assert_eq!(page["bodyKind"], "markup");
    let bad_url = failures[2]["fields"].clone();
    assert_eq!(bad_url["stage"], "url");
    assert_eq!(bad_url["urlKind"], "other scheme");
}
