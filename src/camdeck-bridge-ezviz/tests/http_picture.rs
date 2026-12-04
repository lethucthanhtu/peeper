//! `events.picture` against a mock storage host: redirects, odd statuses, the framed and the
//! plain encrypted envelope, and bodies that are not a picture at all.

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test code")]
use aes::Aes128;
use aes::cipher::generic_array::GenericArray;
use aes::cipher::{BlockEncrypt, KeyInit};
use camdeck_bridge::proto::methods::SecretValue;
use camdeck_bridge_ezviz::api::http::{HttpApi, install_crypto_provider};
use camdeck_bridge_ezviz::api::{ApiError, CloudApi, Session};
use md5::{Digest, Md5};
use secrecy::SecretString;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const SESSION_ID: &str = "FAKE-SESSION-ID-aaa";
const CODE: &str = "ABCDEF";
const JPEG: [u8; 12] = [
    0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0xFF, 0xD9,
];

fn session() -> Session {
    Session {
        session_id: SecretString::from(SESSION_ID.to_string()),
        refresh_session_id: SecretString::from("FAKE-REFRESH-bbb".to_string()),
        api_domain: "apitest.ezvizlife.com".to_string(),
        feature_code: "fake-feature-code-0001".to_string(),
    }
}

fn api(server: &MockServer) -> HttpApi {
    install_crypto_provider();
    HttpApi::with_base_url(&server.uri()).unwrap()
}

fn key(code: &str) -> Option<SecretValue> {
    Some(SecretValue {
        secret: code.to_string(),
    })
}

fn md5_hex(input: &[u8]) -> String {
    Md5::digest(input)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The envelope the cloud builds (fake code only).
fn envelope(plain: &[u8], code: &str) -> Vec<u8> {
    let mut aes_key = [0u8; 16];
    let n = code.len().min(16);
    aes_key[..n].copy_from_slice(&code.as_bytes()[..n]);
    let cipher = Aes128::new(GenericArray::from_slice(&aes_key));
    let pad = 16 - plain.len() % 16;
    let mut data = plain.to_vec();
    data.extend(std::iter::repeat_n(pad as u8, pad));
    let mut out = b"hikencodepicture".to_vec();
    out.extend(md5_hex(md5_hex(code.as_bytes()).as_bytes()).as_bytes());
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

/// One `mutichhikpic` record around an envelope, followed by `extra` bytes.
fn framed(block: &[u8], extra: &[u8]) -> Vec<u8> {
    let mut out = b"mutichhikpic".to_vec();
    out.extend_from_slice(&[0, 1]);
    out.extend_from_slice(&[7, 7, 7, 7]);
    out.extend_from_slice(&((4 + block.len() + extra.len()) as u32).to_be_bytes());
    out.extend_from_slice(&(block.len() as u32).to_be_bytes());
    out.extend_from_slice(block);
    out.extend_from_slice(extra);
    out
}

async fn serve(server: &MockServer, route: &str, response: ResponseTemplate) {
    Mock::given(method("GET"))
        .and(path(route))
        .respond_with(response)
        .mount(server)
        .await;
}

#[tokio::test]
async fn a_redirect_is_followed_without_the_session_headers() {
    let server = MockServer::start().await;
    serve(
        &server,
        "/v3/alarm/picture",
        ResponseTemplate::new(302).insert_header("Location", "/storage/pic.jpg?sig=fake"),
    )
    .await;
    serve(
        &server,
        "/storage/pic.jpg",
        ResponseTemplate::new(200).set_body_bytes(JPEG.to_vec()),
    )
    .await;

    let pic = api(&server)
        .alarm_picture(&session(), "/v3/alarm/picture", None)
        .await
        .unwrap();
    assert_eq!(pic.bytes, JPEG);

    let received = server.received_requests().await.unwrap();
    assert_eq!(received.len(), 2);
    assert!(received[0].headers.get("sessionId").is_some());
    assert!(received[1].headers.get("sessionId").is_none());
    assert!(received[1].headers.get("featureCode").is_none());
}

#[tokio::test]
async fn an_absolute_redirect_from_a_full_url_is_followed() {
    let server = MockServer::start().await;
    let target = format!("{}/cdn/pic.jpg", server.uri());
    serve(
        &server,
        "/storage/pic.jpg",
        ResponseTemplate::new(301).insert_header("Location", target.as_str()),
    )
    .await;
    serve(
        &server,
        "/cdn/pic.jpg",
        ResponseTemplate::new(200).set_body_bytes(JPEG.to_vec()),
    )
    .await;

    let url = format!("{}/storage/pic.jpg?sig=fake", server.uri());
    let pic = api(&server)
        .alarm_picture(&session(), &url, None)
        .await
        .unwrap();
    assert_eq!(pic.bytes, JPEG);
}

#[tokio::test]
async fn a_redirect_loop_stops_after_a_few_hops() {
    let server = MockServer::start().await;
    serve(
        &server,
        "/loop",
        ResponseTemplate::new(302).insert_header("Location", "/loop"),
    )
    .await;
    let err = api(&server)
        .alarm_picture(&session(), "/loop", None)
        .await
        .unwrap_err();
    assert!(matches!(err, ApiError::Protocol(_)), "{err}");
    assert_eq!(server.received_requests().await.unwrap().len(), 4);
}

#[tokio::test]
async fn a_redirect_without_a_target_is_a_protocol_error() {
    let server = MockServer::start().await;
    serve(&server, "/p", ResponseTemplate::new(302)).await;
    let err = api(&server)
        .alarm_picture(&session(), "/p", None)
        .await
        .unwrap_err();
    assert!(matches!(err, ApiError::Protocol(_)), "{err}");
}

#[tokio::test]
async fn a_forbidden_or_missing_picture_is_a_protocol_error() {
    let server = MockServer::start().await;
    serve(&server, "/denied", ResponseTemplate::new(403)).await;
    serve(
        &server,
        "/gone",
        ResponseTemplate::new(404).set_body_string("<html>"),
    )
    .await;
    let api = api(&server);
    for route in ["/denied", "/gone"] {
        let err = api
            .alarm_picture(&session(), route, None)
            .await
            .unwrap_err();
        assert!(matches!(err, ApiError::Protocol(_)), "{route}: {err}");
    }
}

#[tokio::test]
async fn a_framed_envelope_is_opened() {
    let server = MockServer::start().await;
    let body = framed(&envelope(&JPEG, CODE), &[0xAA; 6]);
    serve(
        &server,
        "/p",
        ResponseTemplate::new(200).set_body_bytes(body),
    )
    .await;
    let pic = api(&server)
        .alarm_picture(&session(), "/p", key(CODE))
        .await
        .unwrap();
    assert_eq!(pic.mime, "image/jpeg");
    assert_eq!(pic.bytes, JPEG);
}

#[tokio::test]
async fn an_envelope_with_a_trailer_is_opened() {
    let server = MockServer::start().await;
    let body = [envelope(&JPEG, CODE), b"\r\n".to_vec()].concat();
    serve(
        &server,
        "/p",
        ResponseTemplate::new(200).set_body_bytes(body),
    )
    .await;
    let pic = api(&server)
        .alarm_picture(&session(), "/p", key(CODE))
        .await
        .unwrap();
    assert_eq!(pic.bytes, JPEG);
}

#[tokio::test]
async fn a_wrong_code_is_still_a_wrong_key() {
    let server = MockServer::start().await;
    serve(
        &server,
        "/p",
        ResponseTemplate::new(200).set_body_bytes(envelope(&JPEG, CODE)),
    )
    .await;
    let err = api(&server)
        .alarm_picture(&session(), "/p", key("ZZZZZZ"))
        .await
        .unwrap_err();
    assert!(matches!(err, ApiError::EncryptionKeyWrong), "{err}");
}

#[tokio::test]
async fn a_broken_envelope_or_a_foreign_body_is_not_blamed_on_the_key() {
    let server = MockServer::start().await;
    let mut cut = envelope(&JPEG, CODE);
    cut.truncate(40);
    serve(
        &server,
        "/cut",
        ResponseTemplate::new(200).set_body_bytes(cut),
    )
    .await;
    serve(
        &server,
        "/html",
        ResponseTemplate::new(200).set_body_string("<html>sorry</html>"),
    )
    .await;
    let api = api(&server);
    for route in ["/cut", "/html"] {
        let err = api
            .alarm_picture(&session(), route, key(CODE))
            .await
            .unwrap_err();
        assert!(matches!(err, ApiError::Protocol(_)), "{route}: {err}");
    }
}

#[tokio::test]
async fn an_error_json_with_a_vendor_code_maps_to_that_code() {
    let server = MockServer::start().await;
    serve(
        &server,
        "/p",
        ResponseTemplate::new(200).set_body_string(r#"{"meta":{"code":2009,"message":"x"}}"#),
    )
    .await;
    let err = api(&server)
        .alarm_picture(&session(), "/p", key(CODE))
        .await
        .unwrap_err();
    assert!(matches!(err, ApiError::Vendor { code } if code == "2009"));
}
