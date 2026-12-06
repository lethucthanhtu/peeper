//! Process tests of `peeper-mcp --http` (ADR-0047): the real binary, the token handed over on
//! stdin, exit codes, an exclusive port and shutdown when stdin closes. The fake token is made up.

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test code")]

use std::io::{Read as _, Write as _};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const TOKEN: &str = "pmcp_FAKE-fake-fake-fake-fake-fake-fake-fake-0000";

fn exe() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_peeper-mcp"));
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    cmd
}

fn free_port() -> u16 {
    TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn wait_exit(child: &mut Child, within: Duration) -> Option<i32> {
    let deadline = Instant::now() + within;
    while Instant::now() < deadline {
        if let Some(status) = child.try_wait().unwrap() {
            return status.code();
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    None
}

fn wait_listening(port: u16) -> bool {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if TcpStream::connect_timeout(&addr, Duration::from_millis(200)).is_ok() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

const INITIALIZE: &str = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"0"}}}"#;

fn status_of(port: u16, token: &str) -> u16 {
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    write!(
        stream,
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{INITIALIZE}",
        INITIALIZE.len()
    )
    .unwrap();
    let mut text = String::new();
    let _ = stream.read_to_string(&mut text);
    text.split_whitespace().nth(1).unwrap().parse().unwrap()
}

fn start(port: u16) -> Child {
    let mut child = exe()
        .args(["--http", "--port", &port.to_string()])
        .spawn()
        .unwrap();
    let stdin = child.stdin.as_mut().unwrap();
    writeln!(stdin, "{TOKEN}").unwrap();
    stdin.flush().unwrap();
    assert!(wait_listening(port), "the server did not start");
    child
}

fn output_of(mut child: Child) -> String {
    let mut text = String::new();
    child
        .stdout
        .take()
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    child
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    text
}

#[test]
fn bad_arguments_exit_with_2_and_say_how_to_call_it() {
    for args in [
        vec!["--http"],
        vec!["--http", "--port"],
        vec!["--http", "--port", "0"],
        vec!["--http", "--port", "70000"],
        vec!["--http", "--port", "x"],
        vec!["--port", "50000"],
        vec!["--lan"],
    ] {
        let mut child = exe().args(&args).spawn().unwrap();
        drop(child.stdin.take());
        assert_eq!(
            wait_exit(&mut child, Duration::from_secs(10)),
            Some(2),
            "{args:?}"
        );
        assert!(output_of(child).contains("peeper-mcp:"), "{args:?}");
    }
}

#[test]
fn a_missing_or_short_token_exits_with_2_before_listening() {
    let port = free_port();
    let mut child = exe()
        .args(["--http", "--port", &port.to_string()])
        .spawn()
        .unwrap();
    drop(child.stdin.take());
    assert_eq!(wait_exit(&mut child, Duration::from_secs(10)), Some(2));
    assert!(TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_err());

    let mut child = exe()
        .args(["--http", "--port", &port.to_string()])
        .spawn()
        .unwrap();
    writeln!(child.stdin.as_mut().unwrap(), "pmcp_short").unwrap();
    assert_eq!(wait_exit(&mut child, Duration::from_secs(10)), Some(2));
    let text = output_of(child);
    assert!(!text.contains("pmcp_short"), "{text}");
}

#[test]
fn it_serves_with_the_token_from_stdin_and_stops_when_stdin_closes() {
    let port = free_port();
    let mut child = start(port);
    assert_eq!(
        status_of(port, "pmcp_FAKE-wrong-wrong-wrong-wrong-wrong-wrong-0000"),
        401
    );
    assert_eq!(status_of(port, TOKEN), 200);

    drop(child.stdin.take());
    assert_eq!(
        wait_exit(&mut child, Duration::from_secs(10)),
        Some(0),
        "closing stdin ends the server"
    );
    let text = output_of(child);
    assert!(text.contains("listening on 127.0.0.1"), "{text}");
    assert!(
        !text.contains(TOKEN),
        "the token reached the output: {text}"
    );
    assert!(!text.contains("pmcp_FAKE"), "{text}");
    assert!(TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_err());
}

#[test]
fn a_busy_port_exits_with_3_and_the_other_listener_keeps_it() {
    let holder = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = holder.local_addr().unwrap().port();
    let mut child = exe()
        .args(["--http", "--port", &port.to_string()])
        .spawn()
        .unwrap();
    writeln!(child.stdin.as_mut().unwrap(), "{TOKEN}").unwrap();
    assert_eq!(wait_exit(&mut child, Duration::from_secs(10)), Some(3));
    assert!(!output_of(child).contains(TOKEN));
    drop(holder);
}

#[test]
fn the_listener_is_loopback_only_and_a_wildcard_neighbour_cannot_take_its_traffic() {
    let port = free_port();
    let mut child = start(port);

    let lan = std::net::UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))
        .and_then(|probe| {
            probe.connect((Ipv4Addr::new(192, 0, 2, 1), 9))?;
            probe.local_addr()
        })
        .map(|addr| addr.ip())
        .ok()
        .filter(|ip| !ip.is_loopback() && !ip.is_unspecified());
    if let Some(ip) = lan {
        assert!(
            TcpStream::connect_timeout(&SocketAddr::new(ip, port), Duration::from_secs(2)).is_err(),
            "the port must not answer on the LAN address"
        );
    }

    // Another program asks for the same port on every address; connections to 127.0.0.1 still
    // reach our server, the more specific listener.
    let neighbour = socket2::Socket::new(
        socket2::Domain::IPV4,
        socket2::Type::STREAM,
        Some(socket2::Protocol::TCP),
    )
    .unwrap();
    neighbour.set_reuse_address(true).unwrap();
    if neighbour
        .bind(&SocketAddr::from((Ipv4Addr::UNSPECIFIED, port)).into())
        .is_ok()
    {
        neighbour.listen(8).unwrap();
    }
    assert_eq!(status_of(port, TOKEN), 200);
    child.kill().unwrap();
    let _ = child.wait();
}
