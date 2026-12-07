//! A refused IoT image flip must log the cloud's reason (`meta.message` and
//! `meta.moreInfo.msgDetail`) with ids masked, never a serial, token or address. The log
//! capture is process-global, so this file holds one test.

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test code")]
use camdeck_bridge_ezviz::api::http::{HttpApi, install_crypto_provider};
use camdeck_bridge_ezviz::api::{ApiError, CloudApi, Session};
use camdeck_bridge_ezviz::log::{start_capture, take_captured};
use secrecy::SecretString;
use serde_json::{Value, json};
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const SESSION_ID: &str = "SENTINEL-FLIP-SESSION-aaa";
const SERIAL: &str = "FAKE0001";
const TOKEN_WORD: &str = "tok9Sentinel7Zq";
const MAIL: &str = "someone@example.invalid";

fn session() -> Session {
    Session {
        session_id: SecretString::from(SESSION_ID.to_string()),
        refresh_session_id: SecretString::from("SENTINEL-FLIP-REFRESH-bbb".to_string()),
        api_domain: "apitest.ezvizlife.com".to_string(),
        feature_code: "fake-feature-code-0001".to_string(),
    }
}

#[tokio::test]
async fn refused_iot_flip_logs_the_masked_reason_and_detail() {
    start_capture();
    install_crypto_provider();
    let server = MockServer::start().await;
    Mock::given(method("PUT"))
        .and(path(format!(
            "/v3/iot-feature/feature/{SERIAL}/Video/1/VideoAdjustment/ImageFlip"
        )))
        .and(header("sessionId", SESSION_ID))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "meta": {
                "code": 400,
                "message": "Incorrect request parameter.",
                "moreInfo": {
                    "msgDetail": format!("imageFlipStyle invalid for {SERIAL} {TOKEN_WORD} {MAIL}")
                }
            }
        })))
        .expect(1)
        .mount(&server)
        .await;
    let api = HttpApi::with_base_url(&server.uri()).unwrap();

    let err = api
        .set_image_flip_iot(&session(), SERIAL, true, None)
        .await
        .unwrap_err();
    assert!(
        matches!(&err, ApiError::Vendor { code } if code == "400"),
        "{err}"
    );

    let parsed: Vec<Value> = take_captured()
        .iter()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let text = parsed
        .iter()
        .map(|v| {
            let mut v = v.clone();
            v.as_object_mut().unwrap().remove("ts");
            v.to_string()
        })
        .collect::<Vec<_>>()
        .join("\n");
    for secret in [SESSION_ID, SERIAL, TOKEN_WORD, MAIL, "127.0.0.1"] {
        assert!(!text.contains(secret), "{secret} leaked: {text}");
    }
    let refused = parsed
        .iter()
        .find(|v| v["msg"] == "cloud call refused")
        .expect("the refusal is logged");
    assert_eq!(refused["level"], "warn");
    assert_eq!(refused["fields"]["call"], "image flip iot");
    assert_eq!(refused["fields"]["httpStatus"], 200);
    assert_eq!(refused["fields"]["code"], 400);
    assert_eq!(refused["fields"]["message"], "Incorrect request parameter.");
    assert_eq!(
        refused["fields"]["msgDetail"],
        "imageFlipStyle invalid for # # #"
    );
}
