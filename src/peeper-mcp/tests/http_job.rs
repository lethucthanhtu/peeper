//! Starts the real `peeper-mcp.exe` the way Peeper does (ADR-0047): through the real bridge host
//! `JobSpawner`, which puts `--stdio` first, hands over the token on stdin and kills the process
//! when the handle is dropped. The token is made up.

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test code")]

use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::path::Path;
use std::time::Duration;

use camdeck_bridge::host::job::JobSpawner;
use camdeck_bridge::host::manifest::{LoginKind, Manifest, ProtocolRange};
use camdeck_bridge::host::spawner::{Child, Spawner};
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::net::TcpStream;

const TOKEN: &str = "pmcp_FAKE-fake-fake-fake-fake-fake-fake-fake-0000";
const PIPE: &str = r"\\.\pipe\peeper-mcp-0123456789abcdef";
const INITIALIZE: &str = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"0"}}}"#;

fn manifest(exe: &Path) -> Manifest {
    Manifest {
        id: "peeper-mcp".to_owned(),
        name: "peeper-mcp".to_owned(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
        protocol: ProtocolRange {
            min: "1.0".to_owned(),
            max: "1.0".to_owned(),
        },
        exec: exe.to_path_buf(),
        brands: Vec::new(),
        memory_limit_mb: Some(128),
        display_name: "peeper-mcp".to_owned(),
        i18n_key: None,
        serial: None,
        login: LoginKind::None,
    }
}

fn free_port() -> u16 {
    TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

async fn status_of(port: u16, token: Option<&str>) -> (u16, String) {
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port))
        .await
        .unwrap();
    let auth = token.map_or_else(String::new, |t| format!("Authorization: Bearer {t}\r\n"));
    let request = format!(
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{auth}Content-Type: application/json\r\nAccept: application/json, text/event-stream\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{INITIALIZE}",
        INITIALIZE.len()
    );
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut text = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(10), stream.read_to_end(&mut text)).await;
    let text = String::from_utf8_lossy(&text).into_owned();
    let status = text.split_whitespace().nth(1).unwrap().parse().unwrap();
    (status, text)
}

async fn listening(port: u16) -> bool {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    tokio::time::timeout(Duration::from_millis(500), TcpStream::connect(addr))
        .await
        .is_ok_and(|r| r.is_ok())
}

#[tokio::test]
async fn peeper_starts_http_mode_through_the_real_job_spawner_and_ends_with_its_handle() {
    let data = tempfile::tempdir().unwrap();
    let port = free_port();
    let args = [
        "--http".to_owned(),
        "--port".to_owned(),
        port.to_string(),
        "--pipe".to_owned(),
        PIPE.to_owned(),
    ];
    let exe = Path::new(env!("CARGO_BIN_EXE_peeper-mcp"));
    let Child {
        mut stdin,
        stdout,
        stderr,
        handle,
    } = JobSpawner::default()
        .spawn(&manifest(exe), data.path(), &args)
        .unwrap();

    stdin.write_all(TOKEN.as_bytes()).await.unwrap();
    stdin.write_all(b"\n").await.unwrap();
    stdin.flush().await.unwrap();

    let mut lines = BufReader::new(stderr).lines();
    let ready = tokio::time::timeout(Duration::from_secs(20), async {
        while let Some(line) = lines.next_line().await.unwrap() {
            if line.contains("http listening on") {
                return true;
            }
        }
        false
    })
    .await;
    assert_eq!(ready, Ok(true), "the helper did not report that it listens");

    let (status, text) = status_of(port, None).await;
    assert_eq!(status, 401, "{text}");
    let (status, text) = status_of(port, Some(TOKEN)).await;
    assert_eq!(status, 200, "{text}");
    assert!(text.contains("peeper-mcp"), "{text}");

    let exited = handle.wait();
    drop(handle);
    let code = tokio::time::timeout(Duration::from_secs(10), exited)
        .await
        .expect("the process did not end when its handle was dropped");
    assert!(code.is_some(), "no exit code");
    let mut closed = false;
    for _ in 0..40 {
        if !listening(port).await {
            closed = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(
        closed,
        "the port is still open after the handle was dropped"
    );
    drop((stdin, stdout));
    let mut rest = String::new();
    let _ = lines.into_inner().read_to_string(&mut rest).await;
    assert!(!rest.contains(TOKEN), "the token reached the log");
}
