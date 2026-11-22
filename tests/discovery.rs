//! Owner: T15. Integration tests: discovery.
#![forbid(unsafe_code)]

mod support;

use std::net::SocketAddr;
use std::time::Duration;

use camdeck_core::traits::{DiscoveredDevice, Discovery};
use camdeck_lan::discovery::{Targets, WsDiscovery, match_serials};
use tokio::net::UdpSocket;
use url::Url;
use wiremock::matchers::{body_string_contains, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const DEVICE_INFO: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<env:Envelope xmlns:env="http://www.w3.org/2003/05/soap-envelope" xmlns:tds="http://www.onvif.org/ver10/device/wsdl">
<env:Body><tds:GetDeviceInformationResponse>
<tds:Manufacturer>EZVIZ</tds:Manufacturer><tds:Model>CS-H8c</tds:Model>
<tds:FirmwareVersion>V5.3.0</tds:FirmwareVersion><tds:SerialNumber>FAKESN0001</tds:SerialNumber>
<tds:HardwareId>1</tds:HardwareId>
</tds:GetDeviceInformationResponse></env:Body></env:Envelope>"#;

fn probe_match(relates_to: &str, xaddrs: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<SOAP-ENV:Envelope xmlns:SOAP-ENV="http://www.w3.org/2003/05/soap-envelope" xmlns:wsa="http://schemas.xmlsoap.org/ws/2004/08/addressing" xmlns:d="http://schemas.xmlsoap.org/ws/2005/04/discovery" xmlns:dn="http://www.onvif.org/ver10/network/wsdl">
<SOAP-ENV:Header>
<wsa:MessageID>urn:uuid:11111111-2222-3333-4444-555555555555</wsa:MessageID>
<wsa:RelatesTo>{relates_to}</wsa:RelatesTo>
<wsa:To>http://schemas.xmlsoap.org/ws/2004/08/addressing/role/anonymous</wsa:To>
<wsa:Action>http://schemas.xmlsoap.org/ws/2005/04/discovery/ProbeMatches</wsa:Action>
</SOAP-ENV:Header>
<SOAP-ENV:Body><d:ProbeMatches><d:ProbeMatch>
<wsa:EndpointReference><wsa:Address>urn:uuid:aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee</wsa:Address></wsa:EndpointReference>
<d:Types>dn:NetworkVideoTransmitter</d:Types>
<d:Scopes>onvif://www.onvif.org/name/H8c</d:Scopes>
<d:XAddrs>{xaddrs}</d:XAddrs>
<d:MetadataVersion>1</d:MetadataVersion>
</d:ProbeMatch></d:ProbeMatches></SOAP-ENV:Body></SOAP-ENV:Envelope>"#
    )
}

/// Extracts the `MessageID` text of a probe.
fn message_id(probe: &str) -> String {
    let start = probe.find("MessageID>").expect("probe has MessageID") + "MessageID>".len();
    let end = start + probe[start..].find('<').expect("MessageID closes");
    probe[start..end].to_owned()
}

/// A loopback UDP responder that answers one probe with `replies(message_id)`.
async fn responder<F>(replies: F) -> (SocketAddr, tokio::task::JoinHandle<String>)
where
    F: Fn(&str) -> Vec<String> + Send + 'static,
{
    let sock = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let addr = sock.local_addr().unwrap();
    let task = tokio::spawn(async move {
        let mut buf = vec![0u8; 8192];
        let (n, from) = sock.recv_from(&mut buf).await.unwrap();
        let probe = String::from_utf8_lossy(&buf[..n]).into_owned();
        for reply in replies(&message_id(&probe)) {
            sock.send_to(reply.as_bytes(), from).await.unwrap();
        }
        probe
    });
    (addr, task)
}

async fn device_info_server() -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/onvif/device_service"))
        .and(body_string_contains("GetDeviceInformation"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "application/soap+xml; charset=utf-8")
                .set_body_string(DEVICE_INFO),
        )
        .mount(&server)
        .await;
    server
}

#[tokio::test]
async fn probe_matches_parsed_and_deduped() {
    let server = device_info_server().await;
    let xaddr = format!("{}/onvif/device_service", server.uri());
    // https first in the list: the http XAddr must still be the one kept.
    let xaddrs = format!("https://127.0.0.1:1/onvif/device_service {xaddr}");
    let (addr, task) =
        responder(move |id| vec![probe_match(id, &xaddrs), probe_match(id, &xaddr)]).await;

    let found = WsDiscovery::new(Targets::Unicast(vec![addr]))
        .scan(Duration::from_secs(2))
        .await
        .unwrap();

    let probe = task.await.unwrap();
    assert!(probe.contains("dn:NetworkVideoTransmitter"), "{probe}");
    assert!(message_id(&probe).starts_with("urn:uuid:"), "{probe}");
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].endpoint.scheme(), "http");
    assert_eq!(found[0].serial.as_deref(), Some("FAKESN0001"));
    assert_eq!(found[0].manufacturer.as_deref(), Some("EZVIZ"));
    assert_eq!(found[0].model.as_deref(), Some("CS-H8c"));
    assert_eq!(
        found[0].suggested_preset.as_ref().unwrap().0.as_ref(),
        "ezviz-h8c"
    );
}

#[tokio::test]
async fn ignores_matches_with_wrong_relates_to() {
    let (addr, task) = responder(|_| {
        vec![probe_match(
            "urn:uuid:00000000-0000-0000-0000-000000000000",
            "http://127.0.0.1:1/onvif/device_service",
        )]
    })
    .await;
    let found = WsDiscovery::new(Targets::Unicast(vec![addr]))
        .scan(Duration::from_millis(500))
        .await
        .unwrap();
    task.await.unwrap();
    assert!(found.is_empty(), "{found:?}");
}

#[tokio::test]
async fn unreachable_device_info_keeps_candidate() {
    // GetDeviceInformation is best effort: a dead XAddr still yields a candidate.
    let (addr, task) =
        responder(|id| vec![probe_match(id, "http://127.0.0.1:1/onvif/device_service")]).await;
    let found = WsDiscovery::new(Targets::Unicast(vec![addr]))
        .scan(Duration::from_millis(500))
        .await
        .unwrap();
    task.await.unwrap();
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].serial.is_none());
    assert!(found[0].suggested_preset.is_none());
}

fn device(serial: Option<&str>) -> DiscoveredDevice {
    DiscoveredDevice {
        endpoint: Url::parse("http://192.168.1.20/onvif/device_service").unwrap(),
        manufacturer: Some("EZVIZ".into()),
        model: None,
        name: None,
        serial: serial.map(Into::into),
        suggested_preset: None,
    }
}

#[test]
fn match_serials_pairs_by_serial() {
    let found = [device(Some("FAKESN0001"))];
    assert_eq!(
        match_serials(&[" fakesn0001 ", "FAKESN0002"], &found),
        vec![(0, Some(0)), (1, None)]
    );
    // A device without a serial never matches, even an empty imported serial.
    assert_eq!(match_serials(&[""], &[device(None)]), vec![(0, None)]);
}

#[tokio::test]
async fn enrich_does_not_follow_redirects() {
    // A LAN host answers GetDeviceInformation with a 307 to another address: discovery must not
    // re-POST there.
    let target = device_info_server().await;
    let redirector = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(
            ResponseTemplate::new(307)
                .insert_header("location", format!("{}/onvif/device_service", target.uri())),
        )
        .mount(&redirector)
        .await;
    let xaddr = format!("{}/onvif/device_service", redirector.uri());
    let (addr, task) = responder(move |id| vec![probe_match(id, &xaddr)]).await;

    let found = WsDiscovery::new(Targets::Unicast(vec![addr]))
        .scan(Duration::from_millis(500))
        .await
        .unwrap();

    task.await.unwrap();
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].serial, None, "{found:?}");
    let hits = target.received_requests().await.unwrap();
    assert!(
        hits.is_empty(),
        "the redirect target was contacted: {hits:?}"
    );
}

#[tokio::test]
async fn enrich_rejects_an_oversized_reply() {
    // Valid XML, but larger than the 1 MiB reply limit: the candidate is kept without details.
    let padding = " ".repeat(1024 * 1024 + 1);
    let body = DEVICE_INFO.replace(
        "<tds:Manufacturer>",
        &format!("{padding}<tds:Manufacturer>"),
    );
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "application/soap+xml; charset=utf-8")
                .set_body_string(body),
        )
        .mount(&server)
        .await;
    let xaddr = format!("{}/onvif/device_service", server.uri());
    let (addr, task) = responder(move |id| vec![probe_match(id, &xaddr)]).await;

    let found = WsDiscovery::new(Targets::Unicast(vec![addr]))
        .scan(Duration::from_millis(500))
        .await
        .unwrap();

    task.await.unwrap();
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].serial, None, "{found:?}");
    assert_eq!(found[0].manufacturer, None, "{found:?}");
}
