//! HTTP transport tests (ADR-0047): raw requests check each defence, a real rmcp HTTP client
//! checks the happy path, and a fake Peeper app side answers over an in-memory stream. No camera,
//! account or outside network is involved; the token is a made-up value.

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test code")]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use camdeck_mcp_proto::{
    AppStatus, Call, Duplex, ErrorCode, Failure, MAX_REQUEST_LINE, Reply, Request, Response,
    read_frame, write_frame,
};
use peeper_mcp::http::{self, Log, MAX_BODY};
use peeper_mcp::{Connector, Link};
use rmcp::ServiceExt as _;
use rmcp::model::{CallToolRequestParams, ContentBlock};
use rmcp::transport::StreamableHttpClientTransport;
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use secrecy::SecretString;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio_util::sync::CancellationToken;

const TOKEN: &str = "pmcp_FAKE-fake-fake-fake-fake-fake-fake-fake-0000";
const WRONG: &str = "pmcp_FAKE-wrong-wrong-wrong-wrong-wrong-wrong-0000";

/// A fake Peeper: answers a few calls, with the same gate rules as the real one.
fn fake_peeper(allow: bool, control: bool) -> Connector {
    Arc::new(move || {
        Box::pin(async move {
            let (ours, theirs) = tokio::io::duplex(1 << 20);
            tokio::spawn(async move {
                let (reader, mut writer) = tokio::io::split(theirs);
                let mut reader = BufReader::new(reader);
                while let Ok(Some(request)) =
                    read_frame::<_, Request>(&mut reader, MAX_REQUEST_LINE).await
                {
                    let answer =
                        request
                            .call
                            .check_gate(allow, control)
                            .map(|()| match &request.call {
                                Call::Hello { .. } => Reply::Hello {
                                    app_version: "9.9.9".into(),
                                    protocol: camdeck_mcp_proto::PROTOCOL,
                                    allowed: allow,
                                    control,
                                },
                                Call::AppStatus => Reply::Status(AppStatus {
                                    app: "Peeper".into(),
                                    version: "9.9.9".into(),
                                    eco: false,
                                    cameras_total: 1,
                                    cameras_live: 1,
                                    recording: 0,
                                    grid: 4,
                                    page: 1,
                                    pages: 1,
                                    agents: 1,
                                    control,
                                }),
                                Call::SetEco { on } => Reply::Eco { on: *on },
                                _ => Reply::Done {
                                    message: "done".into(),
                                },
                            });
                    let out = match answer {
                        Ok(reply) => Response::ok(request.id, reply),
                        Err(failure) => Response::err(request.id, failure),
                    };
                    if write_frame(&mut writer, &out).await.is_err() {
                        break;
                    }
                }
            });
            Ok(Box::new(ours) as Box<dyn Duplex>)
        })
    })
}

struct Server {
    port: u16,
    cancel: CancellationToken,
    lines: Arc<Mutex<Vec<String>>>,
    done: tokio::task::JoinHandle<std::io::Result<()>>,
}

async fn start_with(connector: Connector, token: &str) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let cancel = CancellationToken::new();
    let lines: Arc<Mutex<Vec<String>>> = Arc::default();
    let sink = lines.clone();
    let log: Log = Arc::new(move |line| sink.lock().unwrap().push(line.to_owned()));
    let link = Arc::new(Link::new(connector, "test"));
    let done = tokio::spawn(http::serve(
        listener,
        link,
        SecretString::from(token.to_owned()),
        cancel.clone(),
        log,
    ));
    Server {
        port,
        cancel,
        lines,
        done,
    }
}

async fn start() -> Server {
    start_with(fake_peeper(true, false), TOKEN).await
}

const INITIALIZE: &str = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"0"}}}"#;

/// One request on a fresh connection; returns the status line and the whole response text.
async fn send(port: u16, request: &str) -> (u16, String) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut text = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(10), stream.read_to_end(&mut text)).await;
    let text = String::from_utf8_lossy(&text).into_owned();
    let status = text
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    (status, text)
}

/// Like `send`, for a request too big to write before the answer comes: the answer is read while
/// the body is still going out, and a write the server cuts short is not an error. Windows turns
/// a close with unread data into a reset that can swallow the answer; that reads as status 0.
async fn send_big(port: u16, request: String) -> (u16, String) {
    let stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let (mut read, mut write) = stream.into_split();
    let writer = tokio::spawn(async move {
        let _ = write.write_all(request.as_bytes()).await;
        write
    });
    let mut head = [0u8; 64];
    let got = tokio::time::timeout(Duration::from_secs(10), read.read(&mut head))
        .await
        .ok()
        .and_then(Result::ok)
        .unwrap_or(0);
    let text = String::from_utf8_lossy(&head[..got]).into_owned();
    let status = text
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    drop(writer);
    (status, text)
}

/// A POST to `/mcp` with good headers; each argument can be overridden by the tests.
struct Post<'a> {
    host: String,
    token: Option<&'a str>,
    content_type: &'a str,
    origin: Option<&'a str>,
    body: &'a str,
    method: &'a str,
    path: &'a str,
}

impl<'a> Post<'a> {
    fn good(port: u16) -> Post<'a> {
        Post {
            host: format!("127.0.0.1:{port}"),
            token: Some(TOKEN),
            content_type: "application/json",
            origin: None,
            body: INITIALIZE,
            method: "POST",
            path: "/mcp",
        }
    }

    fn text(&self) -> String {
        let mut text = format!(
            "{} {} HTTP/1.1\r\nHost: {}\r\n",
            self.method, self.path, self.host
        );
        if let Some(token) = self.token {
            text += &format!("Authorization: Bearer {token}\r\n");
        }
        if let Some(origin) = self.origin {
            text += &format!("Origin: {origin}\r\n");
        }
        text += &format!(
            "Content-Type: {}\r\nAccept: application/json, text/event-stream\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{}",
            self.content_type,
            self.body.len(),
            self.body
        );
        text
    }
}

#[tokio::test]
async fn a_good_request_reaches_the_mcp_service() {
    let server = start().await;
    let (status, text) = send(server.port, &Post::good(server.port).text()).await;
    assert_eq!(status, 200, "{text}");
    assert!(text.contains("peeper-mcp"), "{text}");
}

#[tokio::test]
async fn localhost_and_ipv6_loopback_names_are_accepted_for_host() {
    let server = start().await;
    for host in ["localhost", "[::1]"] {
        let mut post = Post::good(server.port);
        post.host = format!("{host}:{}", server.port);
        let (status, text) = send(server.port, &post.text()).await;
        assert_eq!(status, 200, "{host}: {text}");
    }
}

#[tokio::test]
async fn a_wrong_host_is_forbidden() {
    let server = start().await;
    for host in [
        "evil.example".to_owned(),
        format!("evil.example:{}", server.port),
        "127.0.0.1".to_owned(),
        format!("127.0.0.1:{}", server.port + 1),
        format!("127.0.0.1.evil.example:{}", server.port),
    ] {
        let mut post = Post::good(server.port);
        post.host = host.clone();
        let (status, text) = send(server.port, &post.text()).await;
        assert_eq!(status, 403, "{host}: {text}");
    }
}

#[tokio::test]
async fn any_origin_is_forbidden() {
    let server = start().await;
    for origin in [
        "https://evil.example",
        "http://127.0.0.1",
        "http://localhost:3000",
        "null",
    ] {
        let mut post = Post::good(server.port);
        post.origin = Some(origin);
        let (status, text) = send(server.port, &post.text()).await;
        assert_eq!(status, 403, "{origin}: {text}");
    }
}

#[tokio::test]
async fn a_missing_or_wrong_token_is_unauthorized_without_detail() {
    let server = start().await;
    for token in [None, Some(WRONG), Some(""), Some("pmcp_short")] {
        let mut post = Post::good(server.port);
        post.token = token;
        let (status, text) = send(server.port, &post.text()).await;
        assert_eq!(status, 401, "{token:?}: {text}");
        assert!(
            text.to_ascii_lowercase()
                .contains("www-authenticate: bearer"),
            "{text}"
        );
        let body = text.split("\r\n\r\n").nth(1).unwrap_or("");
        assert!(body.is_empty(), "no detail in the body: {body}");
    }
}

#[tokio::test]
async fn the_token_is_not_accepted_in_the_url_or_another_scheme() {
    let server = start().await;
    let mut post = Post::good(server.port);
    post.token = None;
    let path = format!("/mcp?token={TOKEN}");
    post.path = &path;
    let (status, _) = send(server.port, &post.text()).await;
    assert_eq!(status, 401);
    let text = post.text().replace(
        "Content-Type:",
        &format!("Authorization: Basic {TOKEN}\r\nContent-Type:"),
    );
    let (status, _) = send(server.port, &text).await;
    assert_eq!(status, 401);
}

#[tokio::test]
async fn a_body_that_is_not_json_content_is_unsupported() {
    let server = start().await;
    for content_type in [
        "text/plain",
        "application/x-www-form-urlencoded",
        "application/jsonp",
    ] {
        let mut post = Post::good(server.port);
        post.content_type = content_type;
        let (status, text) = send(server.port, &post.text()).await;
        assert_eq!(status, 415, "{content_type}: {text}");
    }
}

#[tokio::test]
async fn only_post_to_mcp_is_served() {
    let server = start().await;
    for method in ["GET", "DELETE", "PUT", "PATCH", "OPTIONS", "HEAD"] {
        let mut post = Post::good(server.port);
        post.method = method;
        post.body = "";
        let (status, text) = send(server.port, &post.text()).await;
        assert_eq!(status, 405, "{method}: {text}");
    }
    let mut post = Post::good(server.port);
    post.path = "/";
    assert_eq!(send(server.port, &post.text()).await.0, 404);
    post.path = "/mcp/";
    assert_eq!(send(server.port, &post.text()).await.0, 404);
    post.path = "/.well-known/oauth-protected-resource";
    assert_eq!(send(server.port, &post.text()).await.0, 404);
}

#[tokio::test]
async fn a_request_without_the_required_accept_is_not_acceptable() {
    let server = start().await;
    let text = Post::good(server.port).text().replace(
        "Accept: application/json, text/event-stream",
        "Accept: text/html",
    );
    let (status, text) = send(server.port, &text).await;
    assert_eq!(status, 406, "{text}");
}

#[tokio::test]
async fn an_oversize_body_is_refused() {
    let server = start().await;
    let big = "x".repeat(MAX_BODY + 1);
    let mut post = Post::good(server.port);
    post.body = &big;
    let (status, text) = send_big(server.port, post.text()).await;
    assert!(status == 413 || status == 0, "declared length: {text}");
    let lines = server.lines.lock().unwrap().join("\n");
    assert!(lines.contains("body too large"), "{lines}");

    // The same body with no length up front (chunked) is counted as it arrives.
    let head = format!(
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {TOKEN}\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nConnection: close\r\nTransfer-Encoding: chunked\r\n\r\n",
        server.port
    );
    let mut request = head;
    for piece in big.as_bytes().chunks(64 * 1024) {
        request += &format!(
            "{:x}\r\n{}\r\n",
            piece.len(),
            String::from_utf8_lossy(piece)
        );
    }
    request += "0\r\n\r\n";
    let (status, text) = send_big(server.port, request).await;
    assert!(status == 413 || status == 0, "chunked: {text}");
    let (status, _) = send(server.port, &Post::good(server.port).text()).await;
    assert_eq!(status, 200, "the server still works after an oversize body");
}

#[tokio::test]
async fn neither_the_token_nor_a_sent_value_is_ever_logged() {
    let server = start().await;
    let mut post = Post::good(server.port);
    post.token = Some(WRONG);
    send(server.port, &post.text()).await;
    post.token = None;
    post.host = "evil-host-marker.example".into();
    send(server.port, &post.text()).await;
    let mut post = Post::good(server.port);
    post.origin = Some("https://evil-origin-marker.example");
    send(server.port, &post.text()).await;
    send(server.port, &Post::good(server.port).text()).await;

    let lines = server.lines.lock().unwrap().join("\n");
    assert!(lines.contains("missing or wrong token"), "{lines}");
    assert!(lines.contains("1 in the last minute"), "{lines}");
    for secret in [
        TOKEN,
        WRONG,
        "evil-host-marker",
        "evil-origin-marker",
        "pmcp_",
    ] {
        assert!(
            !lines.contains(secret),
            "{secret} leaked into the log: {lines}"
        );
    }
}

#[tokio::test]
async fn guessing_the_token_gets_slower_after_ten_failures() {
    let server = start().await;
    let mut post = Post::good(server.port);
    post.token = Some(WRONG);
    let text = post.text();
    for _ in 0..9 {
        assert_eq!(send(server.port, &text).await.0, 401);
    }
    let started = std::time::Instant::now();
    assert_eq!(send(server.port, &text).await.0, 401);
    assert!(
        started.elapsed() >= http::FAILURE_DELAY,
        "the tenth failure waited {:?}",
        started.elapsed()
    );
}

#[tokio::test]
async fn failures_never_delay_a_request_with_the_good_token() {
    let server = start().await;
    let mut bad = Post::good(server.port);
    bad.token = Some(WRONG);
    let bad = bad.text();
    for _ in 0..9 {
        assert_eq!(send(server.port, &bad).await.0, 401);
    }
    let waiting: Vec<_> = (0..6)
        .map(|_| {
            let (port, bad) = (server.port, bad.clone());
            tokio::spawn(async move { send(port, &bad).await.0 })
        })
        .collect();
    tokio::time::sleep(Duration::from_millis(100)).await;
    let started = std::time::Instant::now();
    let (status, text) = send(server.port, &Post::good(server.port).text()).await;
    assert_eq!(status, 200, "{text}");
    assert!(
        started.elapsed() < Duration::from_millis(500),
        "a good token waited {:?}",
        started.elapsed()
    );
    for task in waiting {
        assert_eq!(task.await.unwrap(), 401);
    }
}

#[tokio::test]
async fn get_and_delete_without_a_token_are_unauthorized_not_method_errors() {
    let server = start().await;
    for method in ["GET", "DELETE"] {
        let mut post = Post::good(server.port);
        post.method = method;
        post.token = None;
        post.body = "";
        let (status, text) = send(server.port, &post.text()).await;
        assert_eq!(status, 401, "{method}: {text}");
        assert!(
            text.to_ascii_lowercase()
                .contains("www-authenticate: bearer"),
            "{method}: {text}"
        );
        post.token = Some(WRONG);
        assert_eq!(send(server.port, &post.text()).await.0, 401, "{method}");
    }
}

#[tokio::test]
async fn the_server_refuses_a_non_loopback_listener_and_a_short_token() {
    let any = TcpListener::bind("0.0.0.0:0").await.unwrap();
    let link = Arc::new(Link::new(fake_peeper(true, false), "test"));
    let log: Log = Arc::new(|_| {});
    let refused = http::serve(
        any,
        link.clone(),
        SecretString::from(TOKEN.to_owned()),
        CancellationToken::new(),
        log.clone(),
    )
    .await;
    assert!(refused.is_err(), "0.0.0.0 must be refused");

    let local = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let refused = http::serve(
        local,
        link,
        SecretString::from("short".to_owned()),
        CancellationToken::new(),
        log,
    )
    .await;
    assert!(refused.is_err(), "a short token must be refused");
}

#[tokio::test]
async fn cancelling_stops_the_server_and_frees_the_port() {
    let server = start().await;
    server.cancel.cancel();
    let result = tokio::time::timeout(Duration::from_secs(5), server.done)
        .await
        .expect("the server stops");
    assert!(result.unwrap().is_ok());
    // Proving the port is free by binding it, not by a failed connect: a test
    // running in parallel may be handed the freed port and would answer a
    // connect. Such a test holds it only briefly, so retry the bind a while.
    let mut freed = false;
    for _ in 0..50 {
        if TcpListener::bind(("127.0.0.1", server.port)).await.is_ok() {
            freed = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(freed, "the port is free again");
}

async fn http_client(
    port: u16,
    token: &str,
) -> rmcp::service::RunningService<rmcp::RoleClient, ()> {
    let config =
        StreamableHttpClientTransportConfig::with_uri(format!("http://127.0.0.1:{port}/mcp"))
            .auth_header(token);
    ().serve(StreamableHttpClientTransport::from_config(config))
        .await
        .expect("client handshake")
}

#[tokio::test]
async fn an_rmcp_http_client_lists_the_same_tools_and_calls_one() {
    let server = start().await;
    let client = http_client(server.port, TOKEN).await;
    let tools = client.list_all_tools().await.unwrap();
    assert_eq!(tools.len(), 13, "no tool is added or removed over HTTP");
    let read_only: Vec<_> = tools
        .iter()
        .filter(|t| t.annotations.as_ref().and_then(|a| a.read_only_hint) == Some(true))
        .map(|t| t.name.to_string())
        .collect();
    assert_eq!(read_only.len(), 6, "{read_only:?}");

    let result = client
        .call_tool(CallToolRequestParams::new("app_status"))
        .await
        .unwrap();
    let text = result
        .content
        .iter()
        .filter_map(|c| match c {
            ContentBlock::Text(t) => Some(t.text.clone()),
            _ => None,
        })
        .collect::<String>();
    assert!(text.contains("9.9.9"), "{text}");
    assert!(result.is_error != Some(true));
}

#[tokio::test]
async fn the_control_switch_still_gates_actions_over_http() {
    let server = start().await;
    let client = http_client(server.port, TOKEN).await;
    let result = client
        .call_tool(
            CallToolRequestParams::new("set_eco_mode").with_arguments(
                serde_json::json!({ "on": true })
                    .as_object()
                    .unwrap()
                    .clone(),
            ),
        )
        .await
        .unwrap();
    assert_eq!(result.is_error, Some(true), "control is off in the fake");

    let allowed = start_with(fake_peeper(true, true), TOKEN).await;
    let client = http_client(allowed.port, TOKEN).await;
    let result = client
        .call_tool(
            CallToolRequestParams::new("set_eco_mode").with_arguments(
                serde_json::json!({ "on": true })
                    .as_object()
                    .unwrap()
                    .clone(),
            ),
        )
        .await
        .unwrap();
    assert!(result.is_error != Some(true));
}

#[tokio::test]
async fn an_rmcp_client_with_the_wrong_token_cannot_connect() {
    let server = start().await;
    let config = StreamableHttpClientTransportConfig::with_uri(format!(
        "http://127.0.0.1:{}/mcp",
        server.port
    ))
    .auth_header(WRONG);
    let result = ().serve(StreamableHttpClientTransport::from_config(config)).await;
    assert!(result.is_err());
}

#[tokio::test]
async fn peeper_not_running_is_a_tool_error_not_a_crash() {
    let nobody: Connector =
        Arc::new(|| Box::pin(async { Err(std::io::Error::from(std::io::ErrorKind::NotFound)) }));
    let server = start_with(nobody, TOKEN).await;
    let client = http_client(server.port, TOKEN).await;
    let result = client
        .call_tool(CallToolRequestParams::new("app_status"))
        .await
        .unwrap();
    assert_eq!(result.is_error, Some(true));
    let _ = Failure::new(ErrorCode::Unavailable, "unused");
}
