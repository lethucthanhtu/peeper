//! `events.picture` against a mock storage host: the URL rules, a capped number of redirects,
//! a body read that stops at the size cap, error text that never names the URL, and the
//! client settings every request shares (no redirects, fixed user agent).

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test code")]
use std::sync::Arc;
use std::sync::atomic::AtomicU32;
use std::time::Duration;

use camdeck_bridge_imou::api::client::{HttpApi, install_crypto_provider};
use camdeck_bridge_imou::api::{ApiError, CloudApi, Session};
use camdeck_bridge_sdk::http::MAX_PICTURE_HOPS;
use secrecy::SecretString;
use tokio::io::AsyncWriteExt;
use tokio::net::TcpListener;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const JPEG: [u8; 12] = [
    0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0xFF, 0xD9,
];
const CAP: usize = 2 * 1024 * 1024;
const UNUSABLE: &str = "unexpected cloud response: alarm picture URL is not usable";

fn session() -> Session {
    Session {
        account_id: "imo-test".into(),
        app_id: "test-app-id".into(),
        app_secret: SecretString::from("test-app-secret"),
        access_token: SecretString::from("test-access-token"),
        token_expires_at: 1_735_000_000,
        api_domain: String::new(),
        daily_token_requests: Arc::new(AtomicU32::new(0)),
        daily_token_reset_date: Arc::new(std::sync::Mutex::new("2026-11-25".into())),
    }
}

fn api(server: &MockServer) -> HttpApi {
    install_crypto_provider();
    HttpApi::with_base_url(&server.uri()).unwrap()
}

async fn serve(server: &MockServer, route: &str, response: ResponseTemplate) {
    Mock::given(method("GET"))
        .and(path(route))
        .respond_with(response)
        .mount(server)
        .await;
}

#[tokio::test]
async fn a_picture_is_fetched_without_credentials_and_typed_by_its_path() {
    let server = MockServer::start().await;
    serve(
        &server,
        "/pic.PNG",
        ResponseTemplate::new(200).set_body_bytes(JPEG.to_vec()),
    )
    .await;

    let url = format!("{}/pic.PNG?sig=fake-signature", server.uri());
    let pic = api(&server).alarm_picture(&session(), &url).await.unwrap();
    assert_eq!(pic.bytes, JPEG);
    assert_eq!(pic.mime, "image/png");

    let received = server.received_requests().await.unwrap();
    assert_eq!(received.len(), 1);
    assert!(received[0].headers.get("authorization").is_none());
    assert!(!received[0].url.as_str().contains("test-access-token"));
}

#[tokio::test]
async fn relative_and_absolute_redirects_are_followed() {
    let server = MockServer::start().await;
    let absolute = format!("{}/cdn/pic.jpg", server.uri());
    serve(
        &server,
        "/a.jpg",
        ResponseTemplate::new(302).insert_header("Location", "/b.jpg"),
    )
    .await;
    serve(
        &server,
        "/b.jpg",
        ResponseTemplate::new(301).insert_header("Location", absolute.as_str()),
    )
    .await;
    serve(
        &server,
        "/cdn/pic.jpg",
        ResponseTemplate::new(200).set_body_bytes(JPEG.to_vec()),
    )
    .await;

    let url = format!("{}/a.jpg", server.uri());
    let pic = api(&server).alarm_picture(&session(), &url).await.unwrap();
    assert_eq!(pic.bytes, JPEG);
    assert_eq!(server.received_requests().await.unwrap().len(), 3);
}

#[tokio::test]
async fn a_redirect_loop_stops_after_the_hop_cap() {
    let server = MockServer::start().await;
    serve(
        &server,
        "/loop.jpg",
        ResponseTemplate::new(302).insert_header("Location", "/loop.jpg"),
    )
    .await;

    let url = format!("{}/loop.jpg", server.uri());
    let err = api(&server)
        .alarm_picture(&session(), &url)
        .await
        .unwrap_err();
    assert!(matches!(err, ApiError::Protocol(_)), "{err}");
    let requests = server.received_requests().await.unwrap().len();
    assert_eq!(requests, MAX_PICTURE_HOPS + 1);
}

#[tokio::test]
async fn a_redirect_without_a_target_is_refused() {
    let server = MockServer::start().await;
    serve(&server, "/p.jpg", ResponseTemplate::new(302)).await;

    let url = format!("{}/p.jpg", server.uri());
    let err = api(&server)
        .alarm_picture(&session(), &url)
        .await
        .unwrap_err();
    assert_eq!(err.to_string(), UNUSABLE);
}

#[tokio::test]
async fn a_redirect_to_another_scheme_is_refused() {
    let server = MockServer::start().await;
    serve(
        &server,
        "/p.jpg",
        ResponseTemplate::new(302).insert_header("Location", "file:///C:/Windows/win.ini"),
    )
    .await;

    let url = format!("{}/p.jpg", server.uri());
    let err = api(&server)
        .alarm_picture(&session(), &url)
        .await
        .unwrap_err();
    assert_eq!(err.to_string(), UNUSABLE);
}

#[tokio::test]
async fn a_picture_over_the_cap_is_refused_from_its_length() {
    let server = MockServer::start().await;
    serve(
        &server,
        "/big.jpg",
        ResponseTemplate::new(200).set_body_bytes(vec![0u8; CAP + 1]),
    )
    .await;

    let url = format!("{}/big.jpg", server.uri());
    let err = api(&server)
        .alarm_picture(&session(), &url)
        .await
        .unwrap_err();
    assert_eq!(
        err.to_string(),
        "unexpected cloud response: alarm picture exceeds 2 MB"
    );
}

#[tokio::test]
async fn an_endless_chunked_body_is_aborted_at_the_cap() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        // The request is not parsed: any request gets the same endless chunked reply.
        let mut scratch = [0u8; 1024];
        let _ = tokio::io::AsyncReadExt::read(&mut socket, &mut scratch).await;
        socket
            .write_all(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n")
            .await
            .unwrap();
        let chunk = [b"10000\r\n".as_slice(), &[0u8; 0x10000], b"\r\n"].concat();
        let mut sent = 0usize;
        // Returns once the client hangs up; a bridge that buffered everything would
        // never hang up before the 10 s request timeout.
        while socket.write_all(&chunk).await.is_ok() {
            sent += 0x10000;
            if sent > 64 * CAP {
                break;
            }
        }
        sent
    });

    install_crypto_provider();
    let api = HttpApi::with_base_url(&format!("http://127.0.0.1:{port}")).unwrap();
    let url = format!("http://127.0.0.1:{port}/endless.jpg");
    let err = tokio::time::timeout(Duration::from_secs(5), api.alarm_picture(&session(), &url))
        .await
        .expect("the read stops at the cap, not at the timeout")
        .unwrap_err();
    assert_eq!(
        err.to_string(),
        "unexpected cloud response: alarm picture exceeds 2 MB"
    );

    let sent = tokio::time::timeout(Duration::from_secs(5), server)
        .await
        .expect("the client closed the connection")
        .unwrap();
    assert!(sent < 32 * CAP, "{sent} bytes were sent");
}

#[tokio::test]
async fn a_failed_fetch_does_not_name_the_url() {
    // A port nothing listens on.
    let port = {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        l.local_addr().unwrap().port()
    };
    install_crypto_provider();
    let api = HttpApi::with_base_url(&format!("http://127.0.0.1:{port}")).unwrap();
    let url = format!("http://127.0.0.1:{port}/p.jpg?sig=FAKE-SIGNATURE");
    let err = api.alarm_picture(&session(), &url).await.unwrap_err();
    let text = err.to_string();
    assert!(matches!(err, ApiError::Offline(_)), "{text}");
    assert_eq!(text, "cloud unreachable: alarm picture fetch failed");
}

#[tokio::test]
async fn the_cloud_only_serves_https_pictures_from_public_hosts() {
    install_crypto_provider();
    let api = HttpApi::new().unwrap();
    for bad in [
        "http://pic.example.com/a.jpg?sig=FAKE-SIGNATURE",
        "file:///C:/Windows/win.ini",
        "ftp://pic.example.com/a.jpg",
        "//pic.example.com/a.jpg",
        "/relative/a.jpg",
        "https://localhost/a.jpg",
        "https://LOCALHOST./a.jpg",
        "https://127.0.0.1/a.jpg",
        "https://127.1/a.jpg",
        "https://2130706433/a.jpg",
        "https://192.168.1.5/a.jpg",
        "https://10.0.0.1:8443/a.jpg",
        "https://169.254.169.254/latest/meta-data",
        "https://100.64.0.1/a.jpg",
        "https://[::1]/a.jpg",
        "https://[fe80::1]/a.jpg",
        "https://[::ffff:10.0.0.1]/a.jpg",
        "https://printer.local/a.jpg",
        "https://intranet/a.jpg",
        "https://pic.example.com@127.0.0.1/a.jpg",
        "https://user:pw@10.0.0.1/a.jpg",
        "https://nas.lan/a.jpg",
        "https://[::127.0.0.1]/a.jpg",
    ] {
        let err = api.alarm_picture(&session(), bad).await.unwrap_err();
        assert_eq!(err.to_string(), UNUSABLE, "{bad}");
    }
}

#[tokio::test]
async fn api_calls_never_follow_a_redirect_and_send_a_fixed_user_agent() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/openapi/accessToken"))
        .respond_with(ResponseTemplate::new(302).insert_header("Location", "/elsewhere"))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/elsewhere"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&server)
        .await;

    let result = api(&server)
        .login("test-app-id", &SecretString::from("test-secret"))
        .await;
    assert!(result.is_err());

    let received = server.received_requests().await.unwrap();
    assert_eq!(received.len(), 1, "the redirect target was fetched");
    assert_eq!(received[0].url.path(), "/openapi/accessToken");
    let agent = received[0].headers.get("user-agent").unwrap();
    assert_eq!(
        agent.to_str().unwrap(),
        concat!("camdeck-bridge-imou/", env!("CARGO_PKG_VERSION"))
    );
}
