//! The bridge log must say why a setting read failed: the HTTP status, the cloud's result
//! code and the shape (key names and value types) of the reply, never a value, an id or a
//! URL. The log capture is process-global, so this file holds one test.

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test code")]
use camdeck_bridge_ezviz::api::http::{HttpApi, install_crypto_provider};
use camdeck_bridge_ezviz::api::{ApiError, CloudApi, Session};
use camdeck_bridge_ezviz::log::{start_capture, take_captured};
use secrecy::SecretString;
use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const SESSION_ID: &str = "SENTINEL-SESSION-ID-aaa";
const SERIAL: &str = "FAKE0001";
const VALUE: &str = "SENTINEL-VALUE-c41d";
const ID_KEY: &str = "SENTINEL0012345";
/// Two row masks; the first has bit 22 set, one past a 22-column grid.
const AREA: &str = "4194304,777";

fn session() -> Session {
    Session {
        session_id: SecretString::from(SESSION_ID.to_string()),
        refresh_session_id: SecretString::from("SENTINEL-REFRESH-bbb".to_string()),
        api_domain: "apitest.ezvizlife.com".to_string(),
        feature_code: "fake-feature-code-0001".to_string(),
    }
}

#[tokio::test]
async fn failed_setting_reads_log_status_code_and_shape_without_values() {
    start_capture();
    install_crypto_provider();
    let server = MockServer::start().await;
    // Result code fine, body unreadable: the sensitivity reader.
    Mock::given(method("GET"))
        .and(path(format!("/v3/devconfig/v1/sensitivity/{SERIAL}/1")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "meta": {"code": 200, "message": VALUE},
            "mode": VALUE,
            ID_KEY: {"list": [{"x": VALUE}]},
        })))
        .mount(&server)
        .await;
    // Cloud refusal with a reason: the motion area reader.
    Mock::given(method("POST"))
        .and(path("/api/device/queryMotionDetectArea"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "meta": {"code": 1234, "message": format!("Denied for {SERIAL}")},
        })))
        .mount(&server)
        .await;
    let api = HttpApi::with_base_url(&server.uri()).unwrap();
    let s = session();

    let err = api.sensitivity(&s, SERIAL).await.unwrap_err();
    assert!(matches!(err, ApiError::Protocol(_)), "{err}");
    let err = api.motion_area(&s, SERIAL).await.unwrap_err();
    assert!(matches!(err, ApiError::Vendor { .. }), "{err}");

    // The shape from the owner's log (string result code, area as a string) with a
    // mask wider than the grid: refused with the reason, and the INFO line gives the
    // counts that tell which check refused it, never the area itself.
    let owner_shape = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/device/queryMotionDetectArea"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "resultCode": "0",
            "resultDes": VALUE,
            "data": {"width": 22, "height": 2, "area": AREA},
        })))
        .mount(&owner_shape)
        .await;
    let err = HttpApi::with_base_url(&owner_shape.uri())
        .unwrap()
        .motion_area(&s, SERIAL)
        .await
        .unwrap_err();
    assert!(
        matches!(&err, ApiError::Vendor { code } if code == "area:maskTooWide"),
        "{err}"
    );

    let lines = take_captured();
    let parsed: Vec<Value> = lines
        .iter()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    // The timestamp is left out: its digits can contain "777" by chance.
    let text = parsed
        .iter()
        .map(|v| {
            let mut v = v.clone();
            v.as_object_mut().unwrap().remove("ts");
            v.to_string()
        })
        .collect::<Vec<_>>()
        .join("\n");
    for secret in [
        VALUE,
        ID_KEY,
        SESSION_ID,
        SERIAL,
        "127.0.0.1",
        "4194304",
        "777",
    ] {
        assert!(!text.contains(secret), "{secret} leaked: {text}");
    }
    let unreadable = parsed
        .iter()
        .find(|v| v["msg"] == "unreadable cloud response")
        .expect("the unreadable reply is logged");
    assert_eq!(unreadable["level"], "warn");
    assert_eq!(unreadable["fields"]["call"], "sensitivity");
    assert_eq!(unreadable["fields"]["httpStatus"], 200);
    assert_eq!(unreadable["fields"]["code"], 200);
    let shape = unreadable["fields"]["shape"].as_str().unwrap();
    assert!(shape.contains("mode:string"), "{shape}");
    assert!(shape.contains("#:{list:list[1]<{x:string}>}"), "{shape}");
    let refused = parsed
        .iter()
        .find(|v| v["msg"] == "cloud call refused")
        .expect("the refusal is logged");
    assert_eq!(refused["level"], "warn");
    assert_eq!(refused["fields"]["call"], "motion area");
    assert_eq!(refused["fields"]["httpStatus"], 200);
    assert_eq!(refused["fields"]["code"], 1234);
    assert_eq!(refused["fields"]["message"], "Denied for #");

    let reply = parsed
        .iter()
        .find(|v| v["msg"] == "motion area reply")
        .expect("the motion area reply counts are logged");
    assert_eq!(reply["level"], "info");
    assert_eq!(
        reply["fields"]["stats"],
        json!({
            "grid": true, "width": 22, "height": 2, "areaType": "string", "areaLen": 11,
            "areaChars": "digits", "masks": 2, "maxMaskBits": 23,
        })
    );
    let rejected = parsed
        .iter()
        .find(|v| v["msg"] == "unreadable cloud response" && v["fields"]["call"] == "motion area")
        .expect("the refused area is logged");
    assert_eq!(rejected["level"], "warn");
    assert_eq!(rejected["fields"]["issue"], "area:maskTooWide");
}
