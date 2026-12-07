//! WS-Discovery probe on the LAN.
//!
//! One scan sends a WS-Discovery `Probe` for `dn:NetworkVideoTransmitter`, collects the
//! `ProbeMatches` that answer it (matching `RelatesTo`) until the timeout, removes
//! duplicates by XAddr, and then asks each candidate for `GetDeviceInformation`
//! without credentials (best effort, 2 s each) to fill manufacturer, model and serial.

use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4};
use std::time::Duration;

use camdeck_core::error::Error;
use camdeck_core::traits::{BoxFuture, DiscoveredDevice, Discovery};
use quick_xml::Reader;
use quick_xml::events::Event;
use tokio::net::UdpSocket;
use tokio::time::Instant;
use url::Url;

use crate::onvif::parse::parse_device_info;
use crate::onvif::soap::{envelope, get_device_information, xml_escape};
use crate::onvif::{MAX_SOAP_BYTES, read_capped};
use crate::presets::suggest_preset;

/// The WS-Discovery multicast group and port.
pub const MULTICAST_ADDR: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(239, 255, 255, 250), 3702);
/// Timeout of each unauthenticated `GetDeviceInformation`.
const DEVICE_INFO_TIMEOUT: Duration = Duration::from_secs(2);
/// Largest datagram read; WS-Discovery replies are far smaller.
const MAX_DATAGRAM: usize = 65_535;
/// Upper bound of candidates per scan, so a flood of replies cannot grow without limit.
const MAX_CANDIDATES: usize = 256;

const WSA_NS: &str = "http://schemas.xmlsoap.org/ws/2004/08/addressing";
const WSD_NS: &str = "http://schemas.xmlsoap.org/ws/2005/04/discovery";
const DN_NS: &str = "http://www.onvif.org/ver10/network/wsdl";

/// Where probes go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Targets {
    /// Production: `239.255.255.250:3702` on every up, non-loopback IPv4 interface.
    Multicast,
    /// Tests: these addresses only.
    Unicast(Vec<SocketAddr>),
}

/// WS-Discovery client for ONVIF cameras.
#[derive(Clone, Debug)]
pub struct WsDiscovery {
    targets: Targets,
}

impl WsDiscovery {
    pub fn new(targets: Targets) -> Self {
        Self { targets }
    }

    async fn run(&self, timeout: Duration) -> Result<Vec<DiscoveredDevice>, Error> {
        let message_id = format!("urn:uuid:{}", uuid::Uuid::new_v4());
        let probe = probe_xml(&message_id);
        let sockets = self.send_probes(probe.as_bytes()).await?;
        let deadline = Instant::now() + timeout;
        let replies = futures::future::join_all(
            sockets
                .iter()
                .map(|s| collect_replies(s, &message_id, deadline)),
        )
        .await;

        let mut seen = HashSet::new();
        let mut endpoints = Vec::new();
        for m in replies.into_iter().flatten() {
            if endpoints.len() >= MAX_CANDIDATES {
                break;
            }
            if seen.insert(m.endpoint.as_str().to_owned()) {
                endpoints.push(m);
            }
        }
        tracing::debug!(count = endpoints.len(), "WS-Discovery probe matches");

        let client = reqwest::Client::builder()
            .timeout(DEVICE_INFO_TIMEOUT)
            .no_proxy()
            // A LAN host must not steer the probe to another address.
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| Error::Internal(format!("HTTP client: {e}")))?;
        Ok(futures::future::join_all(endpoints.into_iter().map(|m| enrich(&client, m))).await)
    }

    /// Opens the sockets and sends one probe through each. Fails only if no probe went out.
    async fn send_probes(&self, probe: &[u8]) -> Result<Vec<UdpSocket>, Error> {
        let mut sockets = Vec::new();
        let mut last_err = None;
        match &self.targets {
            Targets::Unicast(addrs) => {
                let bind: SocketAddr = if addrs.iter().all(SocketAddr::is_ipv4) {
                    (Ipv4Addr::UNSPECIFIED, 0).into()
                } else {
                    (std::net::Ipv6Addr::UNSPECIFIED, 0).into()
                };
                let sock = UdpSocket::bind(bind).await.map_err(io_err)?;
                let mut sent = false;
                for addr in addrs {
                    match sock.send_to(probe, addr).await {
                        Ok(_) => sent = true,
                        Err(e) => last_err = Some(e),
                    }
                }
                if sent || addrs.is_empty() {
                    sockets.push(sock);
                }
            }
            Targets::Multicast => {
                for ip in multicast_interfaces()? {
                    match multicast_socket(ip) {
                        Ok(sock) => match sock.send_to(probe, MULTICAST_ADDR).await {
                            Ok(_) => sockets.push(sock),
                            Err(e) => last_err = Some(e),
                        },
                        Err(e) => last_err = Some(e),
                    }
                }
            }
        }
        match (sockets.is_empty(), last_err) {
            (true, Some(e)) => Err(io_err(e)),
            _ => Ok(sockets),
        }
    }
}

impl Discovery for WsDiscovery {
    fn scan(&self, timeout: Duration) -> BoxFuture<'_, Result<Vec<DiscoveredDevice>, Error>> {
        Box::pin(self.run(timeout))
    }
}

/// Pairs each imported serial with the index of the discovered device that has the same
/// serial (trimmed, case-insensitive). Empty serials never match.
pub fn match_serials(imported: &[&str], found: &[DiscoveredDevice]) -> Vec<(usize, Option<usize>)> {
    imported
        .iter()
        .enumerate()
        .map(|(i, serial)| {
            let serial = serial.trim();
            let hit = (!serial.is_empty())
                .then(|| {
                    found.iter().position(|d| {
                        d.serial
                            .as_deref()
                            .is_some_and(|s| s.trim().eq_ignore_ascii_case(serial))
                    })
                })
                .flatten();
            (i, hit)
        })
        .collect()
}

fn io_err(e: std::io::Error) -> Error {
    Error::Io(format!("WS-Discovery socket: {e}"))
}

/// Up, non-loopback IPv4 interface addresses.
fn multicast_interfaces() -> Result<Vec<Ipv4Addr>, Error> {
    let ifaces = if_addrs::get_if_addrs().map_err(io_err)?;
    let mut ips: Vec<Ipv4Addr> = ifaces
        .iter()
        .filter(|i| i.is_oper_up() && !i.is_loopback())
        .filter_map(|i| match i.ip() {
            IpAddr::V4(ip) => Some(ip),
            IpAddr::V6(_) => None,
        })
        .collect();
    ips.sort();
    ips.dedup();
    Ok(ips)
}

fn multicast_socket(ip: Ipv4Addr) -> std::io::Result<UdpSocket> {
    use socket2::{Domain, Protocol, Socket, Type};
    let sock = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    sock.bind(&SocketAddr::from((ip, 0)).into())?;
    sock.set_multicast_if_v4(&ip)?;
    sock.set_multicast_ttl_v4(1)?;
    sock.set_nonblocking(true)?;
    UdpSocket::from_std(sock.into())
}

/// Reads replies on one socket until `deadline`, keeping matches for `message_id`.
async fn collect_replies(sock: &UdpSocket, message_id: &str, deadline: Instant) -> Vec<ProbeMatch> {
    let mut out = Vec::new();
    let mut buf = vec![0u8; MAX_DATAGRAM];
    loop {
        match tokio::time::timeout_at(deadline, sock.recv_from(&mut buf)).await {
            Err(_) => break,
            Ok(Ok((n, from))) => match parse_probe_matches(&buf[..n]) {
                Some(reply) if reply.relates_to == message_id => out.extend(reply.matches),
                Some(_) => tracing::trace!(%from, "WS-Discovery reply for another probe"),
                None => tracing::trace!(%from, "WS-Discovery reply not understood"),
            },
            // Windows reports ICMP port-unreachable as a recv error; keep listening.
            Ok(Err(e)) => tracing::trace!(error = %e, "WS-Discovery recv"),
        }
    }
    out
}

async fn enrich(client: &reqwest::Client, m: ProbeMatch) -> DiscoveredDevice {
    let mut dev = DiscoveredDevice {
        endpoint: m.endpoint,
        manufacturer: None,
        model: None,
        name: m.name,
        serial: None,
        suggested_preset: None,
    };
    if dev.endpoint.scheme() != "http" {
        return dev;
    }
    let body = envelope(None, &get_device_information());
    let resp = client
        .post(dev.endpoint.clone())
        .header("content-type", "application/soap+xml; charset=utf-8")
        .body(body)
        .send()
        .await;
    let bytes = match resp {
        Ok(r) if r.status().is_success() => read_capped(r, MAX_SOAP_BYTES).await.ok(),
        Ok(r) => {
            tracing::debug!(status = r.status().as_u16(), "GetDeviceInformation refused");
            None
        }
        Err(e) => {
            tracing::debug!(timeout = e.is_timeout(), "GetDeviceInformation failed");
            None
        }
    };
    if let Some(info) = bytes.and_then(|b| parse_device_info(&b).ok()) {
        let some = |s: String| (!s.is_empty()).then_some(s);
        dev.suggested_preset = suggest_preset(&info.manufacturer);
        dev.manufacturer = some(info.manufacturer);
        dev.model = some(info.model);
        dev.serial = some(info.serial);
    }
    dev
}

fn probe_xml(message_id: &str) -> String {
    format!(
        concat!(
            r#"<?xml version="1.0" encoding="UTF-8"?>"#,
            r#"<s:Envelope xmlns:s="http://www.w3.org/2003/05/soap-envelope" xmlns:a="{wsa}" xmlns:d="{wsd}" xmlns:dn="{dn}">"#,
            "<s:Header>",
            "<a:Action s:mustUnderstand=\"1\">{wsd}/Probe</a:Action>",
            "<a:MessageID>{id}</a:MessageID>",
            "<a:ReplyTo><a:Address>{wsa}/role/anonymous</a:Address></a:ReplyTo>",
            "<a:To s:mustUnderstand=\"1\">urn:schemas-xmlsoap-org:ws:2005:04:discovery</a:To>",
            "</s:Header>",
            "<s:Body><d:Probe><d:Types>dn:NetworkVideoTransmitter</d:Types></d:Probe></s:Body>",
            "</s:Envelope>"
        ),
        wsa = WSA_NS,
        wsd = WSD_NS,
        dn = DN_NS,
        id = xml_escape(message_id),
    )
}

#[derive(Debug, PartialEq, Eq)]
struct ProbeMatch {
    endpoint: Url,
    name: Option<String>,
}

#[derive(Debug, Default, PartialEq, Eq)]
struct ProbeReply {
    relates_to: String,
    matches: Vec<ProbeMatch>,
}

/// Parses a `ProbeMatches` message by local names. `None` if it is not well-formed XML.
fn parse_probe_matches(xml: &[u8]) -> Option<ProbeReply> {
    let s = std::str::from_utf8(xml).ok()?;
    let mut reader = Reader::from_str(s.strip_prefix('\u{feff}').unwrap_or(s));
    let mut reply = ProbeReply::default();
    let mut text = String::new();
    let mut xaddrs = String::new();
    let mut scopes = String::new();
    let mut in_match = false;
    loop {
        match reader.read_event().ok()? {
            Event::Start(e) => {
                if e.local_name().as_ref() == "ProbeMatch" {
                    in_match = true;
                    xaddrs.clear();
                    scopes.clear();
                }
                text.clear();
            }
            Event::Text(t) => text.push_str(&t.xml10_content()),
            Event::CData(t) => text.push_str(&t.xml10_content()),
            Event::GeneralRef(r) => {
                let ch = if r.is_char_ref() {
                    r.resolve_char_ref().ok()?
                } else {
                    match r.xml10_content().as_ref() {
                        "amp" => Some('&'),
                        "lt" => Some('<'),
                        "gt" => Some('>'),
                        "quot" => Some('"'),
                        "apos" => Some('\''),
                        _ => None,
                    }
                };
                text.extend(ch);
            }
            Event::End(e) => {
                let name = e.local_name();
                match name.as_ref() {
                    "RelatesTo" if !in_match => reply.relates_to = text.trim().to_owned(),
                    "XAddrs" if in_match => xaddrs = text.clone(),
                    "Scopes" if in_match => scopes = text.clone(),
                    "ProbeMatch" => {
                        in_match = false;
                        if let Some(endpoint) = pick_xaddr(&xaddrs) {
                            reply.matches.push(ProbeMatch {
                                endpoint,
                                name: scope_name(&scopes),
                            });
                        }
                    }
                    _ => {}
                }
                text.clear();
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Some(reply)
}

/// The first `http` XAddr, else the first parseable one.
fn pick_xaddr(xaddrs: &str) -> Option<Url> {
    let urls: Vec<Url> = xaddrs
        .split_whitespace()
        .filter_map(|x| Url::parse(x).ok())
        .filter(|u| u.host_str().is_some_and(|h| !h.is_empty()))
        .collect();
    let idx = urls.iter().position(|u| u.scheme() == "http").unwrap_or(0);
    urls.into_iter().nth(idx)
}

/// The ONVIF `name` scope (`onvif://www.onvif.org/name/<name>`), percent-decoded.
fn scope_name(scopes: &str) -> Option<String> {
    const PREFIX: &str = "onvif://www.onvif.org/name/";
    let raw = scopes
        .split_whitespace()
        .find_map(|s| s.strip_prefix(PREFIX))?;
    let name = percent_decode(raw).trim().to_owned();
    (!name.is_empty()).then_some(name)
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(h), Some(l)) = (hex(bytes[i + 1]), hex(bytes[i + 2]))
        {
            out.push((h * 16 + l) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Fuzzing and corpus-test entry: every private parser of a reply datagram, on raw bytes.
#[doc(hidden)]
pub fn exercise_probe(bytes: &[u8]) {
    let _ = parse_probe_matches(bytes);
    let text = String::from_utf8_lossy(bytes);
    let _ = pick_xaddr(&text);
    let _ = scope_name(&text);
    let _ = percent_decode(&text);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_has_type_and_message_id() {
        let p = probe_xml("urn:uuid:abc");
        assert!(p.contains("<d:Types>dn:NetworkVideoTransmitter</d:Types>"));
        assert!(p.contains("<a:MessageID>urn:uuid:abc</a:MessageID>"));
        assert!(p.contains(DN_NS));
        assert!(p.contains("http://schemas.xmlsoap.org/ws/2005/04/discovery/Probe"));
    }

    #[test]
    fn parses_reply_with_scope_name_and_http_first() {
        let xml = r#"<e:Envelope xmlns:e="x" xmlns:w="y" xmlns:d="z"><e:Header>
            <w:RelatesTo> urn:uuid:1 </w:RelatesTo></e:Header><e:Body><d:ProbeMatches>
            <d:ProbeMatch><d:Scopes>onvif://www.onvif.org/type/video onvif://www.onvif.org/name/C%E1%BB%95ng%20tr%C6%B0%E1%BB%9Bc</d:Scopes>
            <d:XAddrs>https://10.0.0.2/onvif/device_service http://10.0.0.2/onvif/device_service</d:XAddrs></d:ProbeMatch>
            <d:ProbeMatch><d:XAddrs>not a url</d:XAddrs></d:ProbeMatch>
            </d:ProbeMatches></e:Body></e:Envelope>"#;
        let r = parse_probe_matches(xml.as_bytes()).unwrap();
        assert_eq!(r.relates_to, "urn:uuid:1");
        assert_eq!(r.matches.len(), 1);
        assert_eq!(
            r.matches[0].endpoint.as_str(),
            "http://10.0.0.2/onvif/device_service"
        );
        assert_eq!(r.matches[0].name.as_deref(), Some("Cổng trước"));
    }

    #[test]
    fn malformed_reply_is_none() {
        assert!(parse_probe_matches(b"<a><b></a>").is_none());
        assert!(parse_probe_matches(&[0xff, 0xfe]).is_none());
    }

    #[test]
    fn only_https_is_kept_as_fallback() {
        assert_eq!(pick_xaddr("https://h/x").unwrap().scheme(), "https");
        assert!(pick_xaddr("").is_none());
    }

    #[test]
    fn percent_decode_keeps_bad_escapes() {
        assert_eq!(percent_decode("a%2"), "a%2");
        assert_eq!(percent_decode("a%zz%41"), "a%zzA");
    }
}
