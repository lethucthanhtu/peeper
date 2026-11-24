//! LAN-7: the ONVIF client and the WS-Discovery enrichment client must ignore the proxy
//! environment (`.no_proxy()`), so a camera on the LAN is never reached through a proxy
//! and credentials never go to one.
//!
//! One test, because the proxy variables are process-wide and `reqwest` reads them once.
//! The repo runs tests with `cargo nextest` (a process per test), and this file holds a
//! single test, so setting the environment here cannot race with another test.

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test code")]
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use camdeck_core::secret::SecretError;
use camdeck_core::traits::Discovery;
use camdeck_lan::discovery::{Targets, WsDiscovery};
use camdeck_lan::onvif::{OnvifClient, SecretSource};
use url::Url;

const PROXY_VARS: [&str; 6] = [
    "HTTP_PROXY",
    "http_proxy",
    "HTTPS_PROXY",
    "https_proxy",
    "ALL_PROXY",
    "all_proxy",
];

/// A local HTTP server that answers every request with an empty `200` and counts requests.
fn spawn_http_target() -> (SocketAddr, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let hits = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&hits);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let counter = Arc::clone(&counter);
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                // One read is enough: the request head arrives with the first segment.
                if stream.read(&mut buf).is_ok_and(|n| n > 0) {
                    counter.fetch_add(1, Ordering::SeqCst);
                    let _ = stream.write_all(
                        b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
                    );
                }
            });
        }
    });
    (addr, hits)
}

/// A fake ONVIF device on UDP that answers one WS-Discovery probe with `xaddr`.
fn spawn_discovery_device(xaddr: String) -> SocketAddr {
    let sock = UdpSocket::bind("127.0.0.1:0").unwrap();
    let addr = sock.local_addr().unwrap();
    std::thread::spawn(move || {
        let mut buf = vec![0u8; 65_535];
        let Ok((n, from)) = sock.recv_from(&mut buf) else {
            return;
        };
        let probe = String::from_utf8_lossy(&buf[..n]);
        let id = probe
            .split("<a:MessageID>")
            .nth(1)
            .and_then(|s| s.split("</a:MessageID>").next())
            .unwrap_or_default();
        let reply = format!(
            concat!(
                r#"<e:Envelope xmlns:e="x" xmlns:w="y" xmlns:d="z"><e:Header>"#,
                "<w:RelatesTo>{id}</w:RelatesTo></e:Header><e:Body><d:ProbeMatches>",
                "<d:ProbeMatch><d:XAddrs>{xaddr}</d:XAddrs></d:ProbeMatch>",
                "</d:ProbeMatches></e:Body></e:Envelope>"
            ),
            id = id,
            xaddr = xaddr,
        );
        let _ = sock.send_to(reply.as_bytes(), from);
    });
    addr
}

#[tokio::test]
async fn http_clients_do_not_use_the_proxy_environment() {
    // A "proxy" that only listens; any connection to it is a failure.
    let proxy = TcpListener::bind("127.0.0.1:0").unwrap();
    proxy.set_nonblocking(true).unwrap();
    let proxy_url = format!("http://{}", proxy.local_addr().unwrap());
    // SAFETY: this is the only test in this integration-test binary and it sets the
    // environment before any other thread of the process reads it (the helper threads
    // below are started later and never touch the environment); `reqwest` reads the proxy
    // variables only when a client is built, which happens after this point.
    unsafe {
        for var in PROXY_VARS {
            std::env::set_var(var, &proxy_url);
        }
        std::env::remove_var("NO_PROXY");
        std::env::remove_var("no_proxy");
    }

    let (target, hits) = spawn_http_target();

    // ONVIF client: a real SOAP call to the target (the answer is not a valid SOAP reply,
    // so the call errors; only where the connection goes matters).
    let device_url = Url::parse(&format!("http://{target}/onvif/device_service")).unwrap();
    let secret: SecretSource = Arc::new(|| Box::pin(async { Err(SecretError::NotFound) }));
    let client = OnvifClient::new(device_url, None, secret, Duration::from_secs(2)).unwrap();
    let _ = client.get_device_information().await;
    assert!(
        hits.load(Ordering::SeqCst) > 0,
        "ONVIF client did not reach the target directly"
    );
    assert!(
        matches!(proxy.accept(), Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock),
        "ONVIF client connected to the proxy from the environment"
    );

    // WS-Discovery: the probe finds the fake device, then the enrichment client asks the
    // same target for GetDeviceInformation.
    let before = hits.load(Ordering::SeqCst);
    let xaddr = format!("http://{target}/onvif/device_service");
    let device = spawn_discovery_device(xaddr);
    let found = WsDiscovery::new(Targets::Unicast(vec![device]))
        .scan(Duration::from_millis(500))
        .await
        .unwrap();
    assert_eq!(found.len(), 1, "the fake device was not discovered");
    assert!(
        hits.load(Ordering::SeqCst) > before,
        "discovery client did not reach the target directly"
    );
    assert!(
        matches!(proxy.accept(), Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock),
        "discovery client connected to the proxy from the environment"
    );
}
