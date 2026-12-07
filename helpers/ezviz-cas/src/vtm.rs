//! VTM/VTDU stream client: the raw-TCP protocol EZVIZ uses to relay live view and SD-card
//! playback (MPEG-PS) from a camera through the cloud.
//!
//! Wire format ported from pyEzvizApi by RenierM26 (Apache-2.0, commit
//! d6b15d0628954c1913f03a2b83f393394cb22a19), `streaming/cloud/protocol.py` and
//! `streaming/cloud/playback.py`. Details in docs/recon/ezviz-netstream-re.md §VTM.
//!
//! Packet: 8-byte big-endian header `[0x24, channel, len u16, seq u16, msgcode u16]` + body.
//! The client only ever sends `STREAMINFO_REQ`, `KEEPALIVE_REQ`/`KEEPALIVE_RSP` and a socket
//! shutdown; there is no command path to the camera.
//!
//! The stream URL and the session fields of the response carry the relay token, so they are
//! [`Secret`]s; errors are fixed strings with numeric codes.

use std::fmt;
use std::io::{self, ErrorKind, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

use crate::redact::Secret;

pub const MAGIC: u8 = 0x24;
pub const HEADER_LEN: usize = 8;
pub const CLIENT_VERSION: &str = "v3.6.3.20221124";
/// Vendor trailer that ends an SD playback range (`$kih` 04 03 02 01).
pub const PLAYBACK_TRAILER: [u8; 8] = [0x24, 0x6b, 0x69, 0x68, 0x04, 0x03, 0x02, 0x01];

pub mod chan {
    pub const MESSAGE: u8 = 0x00;
    pub const STREAM: u8 = 0x01;
    pub const PLAYBACK: u8 = 0x02;
    pub const ENC_MESSAGE: u8 = 0x0a;
    pub const ENC_STREAM: u8 = 0x0b;
    pub fn known(c: u8) -> bool {
        matches!(c, MESSAGE | STREAM | PLAYBACK | ENC_MESSAGE | ENC_STREAM)
    }
}

pub mod code {
    pub const KEEPALIVE_REQ: u16 = 0x132;
    pub const KEEPALIVE_RSP: u16 = 0x133;
    pub const STREAMINFO_REQ: u16 = 0x13b;
    pub const STREAMINFO_RSP: u16 = 0x13c;
    pub const STREAMINFO_NOTIFY: u16 = 0x13d;
    pub const ECDH_NOTIFY: u16 = 0x14a;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VtmError {
    Connect,
    Io,
    BadMagic,
    UnknownChannel(u8),
    Protobuf,
    /// No `STREAMINFO_RSP` within the control-packet budget.
    NoStreamInfo,
    /// `result` of the final `STREAMINFO_RSP` (device offline, bad token, ...).
    StreamInfo(i64),
    /// Peer closed inside a packet.
    Truncated,
    /// Encrypted transport (channel 0x0a/0x0b, ECDH): not supported, as in pyEzvizApi.
    EncryptedTransport,
    BadUrl,
    /// A `streamurl` redirect pointed at a host the relay policy refuses.
    RedirectRefused,
}

impl fmt::Display for VtmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            VtmError::Connect => f.write_str("vtm: connect failed"),
            VtmError::Io => f.write_str("vtm: socket error"),
            VtmError::BadMagic => f.write_str("vtm: bad packet magic"),
            VtmError::UnknownChannel(c) => write!(f, "vtm: unknown channel 0x{c:02x}"),
            VtmError::Protobuf => f.write_str("vtm: malformed protobuf"),
            VtmError::NoStreamInfo => f.write_str("vtm: no stream info response"),
            VtmError::StreamInfo(r) => write!(f, "vtm: stream info result {r}"),
            VtmError::Truncated => f.write_str("vtm: stream ended inside a packet"),
            VtmError::EncryptedTransport => f.write_str("vtm: encrypted transport unsupported"),
            VtmError::BadUrl => f.write_str("vtm: bad stream url"),
            VtmError::RedirectRefused => f.write_str("vtm: redirect to a refused host"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    pub channel: u8,
    pub len: u16,
    pub seq: u16,
    pub code: u16,
}

pub fn encode_packet(channel: u8, code: u16, seq: u16, body: &[u8]) -> Vec<u8> {
    assert!(body.len() <= u16::MAX as usize, "vtm body too long");
    let mut v = Vec::with_capacity(HEADER_LEN + body.len());
    v.push(MAGIC);
    v.push(channel);
    v.extend_from_slice(&(body.len() as u16).to_be_bytes());
    v.extend_from_slice(&seq.to_be_bytes());
    v.extend_from_slice(&code.to_be_bytes());
    v.extend_from_slice(body);
    v
}

pub fn decode_header(h: &[u8]) -> Result<Header, VtmError> {
    if h.len() < HEADER_LEN || h[0] != MAGIC {
        return Err(VtmError::BadMagic);
    }
    if !chan::known(h[1]) {
        return Err(VtmError::UnknownChannel(h[1]));
    }
    let be = |i: usize| u16::from_be_bytes([h[i], h[i + 1]]);
    Ok(Header {
        channel: h[1],
        len: be(2),
        seq: be(4),
        code: be(6),
    })
}

// ---- minimal protobuf -------------------------------------------------------------------

pub mod pb {
    use super::VtmError;

    pub fn varint(out: &mut Vec<u8>, mut v: u64) {
        while v >= 0x80 {
            out.push((v as u8) | 0x80);
            v >>= 7;
        }
        out.push(v as u8);
    }

    pub fn uint(out: &mut Vec<u8>, field: u32, v: u64) {
        varint(out, (field as u64) << 3);
        varint(out, v);
    }

    pub fn bytes(out: &mut Vec<u8>, field: u32, b: &[u8]) {
        varint(out, ((field as u64) << 3) | 2);
        varint(out, b.len() as u64);
        out.extend_from_slice(b);
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum Val {
        Int(u64),
        Bytes(Vec<u8>),
    }

    fn read_varint(b: &[u8], i: &mut usize) -> Result<u64, VtmError> {
        let mut v = 0u64;
        for shift in (0..64).step_by(7) {
            let &x = b.get(*i).ok_or(VtmError::Protobuf)?;
            *i += 1;
            v |= ((x & 0x7f) as u64) << shift;
            if x & 0x80 == 0 {
                return Ok(v);
            }
        }
        Err(VtmError::Protobuf)
    }

    pub fn fields(b: &[u8]) -> Result<Vec<(u32, Val)>, VtmError> {
        let mut out = Vec::new();
        let mut i = 0;
        while i < b.len() {
            let key = read_varint(b, &mut i)?;
            let field = u32::try_from(key >> 3).map_err(|_| VtmError::Protobuf)?;
            if field == 0 {
                return Err(VtmError::Protobuf);
            }
            let fixed = |i: &mut usize, n: usize| -> Result<Val, VtmError> {
                let s = b.get(*i..*i + n).ok_or(VtmError::Protobuf)?;
                *i += n;
                let mut a = [0u8; 8];
                a[..n].copy_from_slice(s);
                Ok(Val::Int(u64::from_le_bytes(a)))
            };
            let v = match key & 7 {
                0 => Val::Int(read_varint(b, &mut i)?),
                1 => fixed(&mut i, 8)?,
                5 => fixed(&mut i, 4)?,
                2 => {
                    let n =
                        usize::try_from(read_varint(b, &mut i)?).map_err(|_| VtmError::Protobuf)?;
                    let end = i.checked_add(n).ok_or(VtmError::Protobuf)?;
                    let s = b.get(i..end).ok_or(VtmError::Protobuf)?;
                    i = end;
                    Val::Bytes(s.to_vec())
                }
                _ => return Err(VtmError::Protobuf),
            };
            out.push((field, v));
        }
        Ok(out)
    }
}

pub fn stream_info_request(
    url: &Secret,
    vtm_stream_key: Option<&Secret>,
    timeout: Option<u32>,
) -> Vec<u8> {
    let mut b = Vec::new();
    pb::bytes(&mut b, 1, url.expose().as_bytes());
    if let Some(k) = vtm_stream_key.filter(|k| !k.is_empty()) {
        pb::bytes(&mut b, 2, k.expose().as_bytes());
    }
    pb::bytes(&mut b, 3, CLIENT_VERSION.as_bytes());
    pb::uint(&mut b, 4, 0);
    pb::bytes(&mut b, 6, CLIENT_VERSION.as_bytes());
    if let Some(t) = timeout {
        pb::uint(&mut b, 8, t as u64);
    }
    b
}

pub fn keepalive_body(ssn: &Secret) -> Vec<u8> {
    let mut b = Vec::new();
    pb::bytes(&mut b, 1, ssn.expose().as_bytes());
    b
}

/// Decoded `StreamInfoRsp`. Session and redirect fields are secrets.
#[derive(Debug, Clone, Default)]
pub struct StreamInfo {
    pub result: i64,
    pub datakey: i64,
    /// Base64 of the 40-byte IMKH media header.
    pub streamhead: Option<String>,
    pub streamssn: Option<Secret>,
    pub vtmstreamkey: Option<Secret>,
    pub streamurl: Option<Secret>,
    /// Peer public key present: the server wants the ECDH-encrypted transport.
    pub has_peer_key: bool,
    pub has_aesmd5: bool,
}

pub fn parse_stream_info(body: &[u8]) -> Result<StreamInfo, VtmError> {
    let mut s = StreamInfo::default();
    let text = |v: pb::Val| match v {
        pb::Val::Bytes(b) => String::from_utf8(b).ok().filter(|t| !t.is_empty()),
        pb::Val::Int(_) => None,
    };
    for (f, v) in pb::fields(body)? {
        match (f, v) {
            (1, pb::Val::Int(n)) => s.result = n as i32 as i64,
            (2, pb::Val::Int(n)) => s.datakey = n as i64,
            (3, v) => s.streamhead = text(v),
            (4, v) => s.streamssn = text(v).map(Secret::new),
            (5, v) => s.vtmstreamkey = text(v).map(Secret::new),
            (7, v) => s.streamurl = text(v).map(Secret::new),
            (9, v) => s.has_aesmd5 = text(v).is_some(),
            (11, v) => s.has_peer_key = text(v).is_some(),
            _ => {}
        }
    }
    Ok(s)
}

/// `host`, `port` of a `ysproto://host:port/...` URL.
pub fn url_endpoint(url: &Secret) -> Result<(String, u16), VtmError> {
    let rest = url
        .expose()
        .strip_prefix("ysproto://")
        .ok_or(VtmError::BadUrl)?;
    let auth = rest.split(['/', '?']).next().unwrap_or("");
    let (host, port) = if let Some(r) = auth.strip_prefix('[') {
        let (h, p) = r.split_once("]:").ok_or(VtmError::BadUrl)?;
        (h, p)
    } else {
        auth.rsplit_once(':').ok_or(VtmError::BadUrl)?
    };
    let port: u16 = port.parse().map_err(|_| VtmError::BadUrl)?;
    if host.is_empty() || port == 0 {
        return Err(VtmError::BadUrl);
    }
    Ok((host.to_owned(), port))
}

/// EZVIZ cloud domains, as in the bridge's `valid_api_host` (`camdeck-bridge-ezviz` `region.rs`).
const EZVIZ_SUFFIXES: [&str; 2] = [".ezvizlife.com", ".ezvizru.com"];

/// Whether a server-supplied `streamurl` redirect may be followed to `host`, so a tampered
/// reply cannot send the relay token to a loopback, LAN or arbitrary third-party host.
///
/// Accepts a public IP literal (relays are normally reached by IP) or a host name under an EZVIZ
/// cloud domain. Refuses `localhost`, other single-label or foreign names (this also rejects the
/// numeric forms `2130706433` and `0x7f.1`), and every non-public IP literal: loopback, RFC 1918,
/// CGNAT, link-local, unspecified, multicast, broadcast, documentation, benchmarking, reserved,
/// IPv6 unique-local and the IPv4-embedding mapped, compatible, NAT64 and 6to4 forms.
/// A host name is not resolved here, so a name under an EZVIZ domain is trusted to resolve
/// publicly.
fn redirect_host_allowed(host: &str) -> bool {
    match host.parse::<IpAddr>() {
        Ok(ip) => public_ip(ip),
        Err(_) => ezviz_host(host),
    }
}

fn public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => public_v4(v4),
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4() {
                return public_v4(v4);
            }
            let s = v6.segments();
            !(v6.is_unspecified()
                || v6.is_loopback()
                || v6.is_multicast()
                || s[0] & 0xfe00 == 0xfc00 // unique local
                || s[0] & 0xffc0 == 0xfe80 // link local
                || s[0] & 0xffc0 == 0xfec0 // site local
                || (s[0] == 0x2001 && s[1] == 0x0db8) // documentation
                || (s[0] == 0x0064 && s[1] == 0xff9b) // NAT64
                || s[0] == 0x2002) // 6to4
        }
    }
}

fn public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(ip.is_unspecified()
        || ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_multicast()
        || ip.is_broadcast()
        || a == 0
        || a >= 240 // reserved
        || (a == 100 && b & 0xc0 == 64) // CGNAT 100.64.0.0/10
        || (a == 192 && b == 0 && c == 0) // IETF protocol assignments
        || (a == 192 && b == 0 && c == 2) // documentation
        || (a == 198 && b & 0xfe == 18) // benchmarking
        || (a == 198 && b == 51 && c == 100) // documentation
        || (a == 203 && b == 0 && c == 113)) // documentation
}

fn ezviz_host(host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    if host.len() > 253 {
        return false;
    }
    let Some(suffix) = EZVIZ_SUFFIXES.iter().find(|s| host.ends_with(**s)) else {
        return false;
    };
    host[..host.len() - suffix.len()].split('.').all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    })
}

// ---- transport ---------------------------------------------------------------------------

pub trait Conn: Read + Write {
    fn shutdown(&mut self) {}
}

impl Conn for TcpStream {
    fn shutdown(&mut self) {
        let _ = TcpStream::shutdown(self, Shutdown::Both);
    }
}

pub trait Connector {
    type C: Conn;
    fn connect(&mut self, host: &str, port: u16) -> io::Result<Self::C>;
}

/// Plain TCP with a short read timeout, so the client can send keepalives while idle.
pub struct Tcp {
    pub connect_timeout: Duration,
    pub poll: Duration,
}

impl Default for Tcp {
    fn default() -> Self {
        Self {
            connect_timeout: Duration::from_secs(10),
            poll: Duration::from_millis(250),
        }
    }
}

impl Connector for Tcp {
    type C = TcpStream;
    fn connect(&mut self, host: &str, port: u16) -> io::Result<TcpStream> {
        let mut last = io::Error::new(ErrorKind::NotFound, "no address");
        for a in (host, port).to_socket_addrs()? {
            match TcpStream::connect_timeout(&a, self.connect_timeout) {
                Ok(s) => {
                    s.set_nodelay(true)?;
                    s.set_read_timeout(Some(self.poll))?;
                    s.set_write_timeout(Some(self.connect_timeout))?;
                    return Ok(s);
                }
                Err(e) => last = e,
            }
        }
        Err(last)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Event {
    /// MPEG-PS bytes from a media channel.
    Media(Vec<u8>),
    /// Nothing within one poll interval (keepalives are handled).
    Idle,
    /// End of stream: vendor trailer or orderly close at a packet boundary.
    Eof,
}

#[derive(Debug, Default, Clone, Copy)]
pub struct Counters {
    pub packets: u64,
    pub media_bytes: u64,
    pub control: u64,
    pub keepalives_sent: u64,
    pub redirects: u32,
}

pub struct Client<K: Connector> {
    connector: K,
    conn: Option<K::C>,
    seq: u16,
    buf: Vec<u8>,
    playback: bool,
    pub info: Option<StreamInfo>,
    pub keepalive: Duration,
    last_keepalive: Instant,
    pub counters: Counters,
}

impl<K: Connector> Client<K> {
    pub fn new(connector: K, playback: bool) -> Self {
        Self {
            connector,
            conn: None,
            seq: 0,
            buf: Vec::new(),
            playback,
            info: None,
            keepalive: Duration::from_secs(5),
            last_keepalive: Instant::now(),
            counters: Counters::default(),
        }
    }

    fn send(&mut self, channel: u8, code: u16, body: &[u8]) -> Result<(), VtmError> {
        let p = encode_packet(channel, code, self.seq, body);
        self.seq = self.seq.wrapping_add(1);
        let c = self.conn.as_mut().ok_or(VtmError::Io)?;
        c.write_all(&p)
            .and_then(|_| c.flush())
            .map_err(|_| VtmError::Io)
    }

    /// One packet, `Ok(None)` on a poll timeout, `Err(Truncated)`/`Ok(Some(None))`-style EOF
    /// handled by the caller through [`Read::read`] returning 0.
    fn read_packet(&mut self) -> Result<Option<(Header, Vec<u8>)>, ReadEnd> {
        loop {
            if self.buf.len() >= HEADER_LEN {
                if self.buf[..HEADER_LEN] == PLAYBACK_TRAILER {
                    return Err(ReadEnd::Eof);
                }
                let h = decode_header(&self.buf).map_err(ReadEnd::Err)?;
                let total = HEADER_LEN + h.len as usize;
                if self.buf.len() >= total {
                    let body = self.buf[HEADER_LEN..total].to_vec();
                    self.buf.drain(..total);
                    self.counters.packets += 1;
                    return Ok(Some((h, body)));
                }
            }
            let c = self.conn.as_mut().ok_or(ReadEnd::Err(VtmError::Io))?;
            let mut tmp = [0u8; 16384];
            match c.read(&mut tmp) {
                Ok(0) => {
                    return Err(if self.buf.is_empty() {
                        ReadEnd::Eof
                    } else {
                        ReadEnd::Err(VtmError::Truncated)
                    });
                }
                Ok(n) => self.buf.extend_from_slice(&tmp[..n]),
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                    return Ok(None);
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(_) => return Err(ReadEnd::Err(VtmError::Io)),
            }
        }
    }

    /// Connects, sends `STREAMINFO_REQ` and follows up to 3 redirects. `deadline` bounds the
    /// wait for each response.
    pub fn start(
        &mut self,
        url: &Secret,
        timeout: Option<u32>,
        deadline: Duration,
    ) -> Result<&StreamInfo, VtmError> {
        let mut url = url.clone();
        let mut key: Option<Secret> = None;
        let mut redirects = 0;
        loop {
            let (host, port) = url_endpoint(&url)?;
            self.close();
            self.conn = Some(
                self.connector
                    .connect(&host, port)
                    .map_err(|_| VtmError::Connect)?,
            );
            self.buf.clear();
            self.seq = 0;
            self.send(
                chan::MESSAGE,
                code::STREAMINFO_REQ,
                &stream_info_request(&url, key.as_ref(), timeout),
            )?;
            let until = Instant::now() + deadline;
            let mut control = 0;
            let info = loop {
                if control >= 20 || Instant::now() >= until {
                    return Err(VtmError::NoStreamInfo);
                }
                match self.read_packet() {
                    Ok(Some((h, body))) => {
                        control += 1;
                        if h.code == code::STREAMINFO_RSP {
                            break parse_stream_info(&body)?;
                        }
                    }
                    Ok(None) => {}
                    Err(ReadEnd::Eof) => return Err(VtmError::NoStreamInfo),
                    Err(ReadEnd::Err(e)) => return Err(e),
                }
            };
            if info.result != 0
                && redirects < 3
                && let (Some(u), Some(k)) = (&info.streamurl, &info.vtmstreamkey)
            {
                if !redirect_host_allowed(&url_endpoint(u)?.0) {
                    return Err(VtmError::RedirectRefused);
                }
                url = u.clone();
                key = Some(k.clone());
                redirects += 1;
                self.counters.redirects = redirects;
                continue;
            }
            if info.result != 0 {
                return Err(VtmError::StreamInfo(info.result));
            }
            self.last_keepalive = Instant::now();
            return Ok(self.info.insert(info));
        }
    }

    fn ssn(&self) -> Option<Secret> {
        self.info.as_ref().and_then(|i| i.streamssn.clone())
    }

    /// Next media chunk; sends periodic keepalives and answers the server's.
    pub fn next_event(&mut self) -> Result<Event, VtmError> {
        loop {
            if self.last_keepalive.elapsed() >= self.keepalive {
                if let Some(s) = self.ssn() {
                    self.send(chan::MESSAGE, code::KEEPALIVE_REQ, &keepalive_body(&s))?;
                    self.counters.keepalives_sent += 1;
                }
                self.last_keepalive = Instant::now();
            }
            let (h, body) = match self.read_packet() {
                Ok(Some(p)) => p,
                Ok(None) => return Ok(Event::Idle),
                Err(ReadEnd::Eof) => return Ok(Event::Eof),
                Err(ReadEnd::Err(e)) => return Err(e),
            };
            match h.channel {
                chan::STREAM => {}
                chan::PLAYBACK if self.playback => {}
                chan::ENC_STREAM | chan::ENC_MESSAGE => return Err(VtmError::EncryptedTransport),
                _ => {
                    self.counters.control += 1;
                    if h.code == code::KEEPALIVE_REQ {
                        if let Some(s) = self.ssn() {
                            self.send(chan::MESSAGE, code::KEEPALIVE_RSP, &keepalive_body(&s))?;
                            self.counters.keepalives_sent += 1;
                        }
                        self.last_keepalive = Instant::now();
                    } else if h.code == code::ECDH_NOTIFY {
                        return Err(VtmError::EncryptedTransport);
                    }
                    continue;
                }
            }
            self.counters.media_bytes += body.len() as u64;
            return Ok(Event::Media(body));
        }
    }

    /// Ends the stream: socket shutdown, as pyEzvizApi does.
    pub fn close(&mut self) {
        if let Some(mut c) = self.conn.take() {
            c.shutdown();
        }
    }
}

impl<K: Connector> Drop for Client<K> {
    fn drop(&mut self) {
        self.close();
    }
}

enum ReadEnd {
    Eof,
    Err(VtmError),
}

/// Scripted VTM server for tests here and in [`crate::bridge`].
#[cfg(test)]
pub(crate) mod fake {
    use super::*;
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::rc::Rc;

    /// Scripted server: each connection replays a list of reads and records what was written.
    pub struct FakeConn {
        pub reads: VecDeque<io::Result<Vec<u8>>>,
        pub written: Rc<RefCell<Vec<u8>>>,
    }

    impl Read for FakeConn {
        fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
            match self.reads.pop_front() {
                None => Ok(0),
                Some(Err(e)) => Err(e),
                Some(Ok(mut b)) => {
                    let n = b.len().min(out.len());
                    out[..n].copy_from_slice(&b[..n]);
                    if n < b.len() {
                        self.reads.push_front(Ok(b.split_off(n)));
                    }
                    Ok(n)
                }
            }
        }
    }

    impl Write for FakeConn {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            self.written.borrow_mut().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl Conn for FakeConn {}

    pub type ConnLog = (String, u16, Rc<RefCell<Vec<u8>>>);

    #[derive(Default)]
    pub struct FakeNet {
        pub scripts: VecDeque<Vec<io::Result<Vec<u8>>>>,
        pub log: Rc<RefCell<Vec<ConnLog>>>,
    }

    impl Connector for FakeNet {
        type C = FakeConn;
        fn connect(&mut self, host: &str, port: u16) -> io::Result<FakeConn> {
            let reads = self
                .scripts
                .pop_front()
                .ok_or_else(|| io::Error::other("refused"))?;
            let written = Rc::new(RefCell::new(Vec::new()));
            self.log
                .borrow_mut()
                .push((host.into(), port, written.clone()));
            Ok(FakeConn {
                reads: reads.into(),
                written,
            })
        }
    }

    pub fn rsp(fields: &[(u32, &str)], result: u64) -> Vec<u8> {
        let mut b = Vec::new();
        pb::uint(&mut b, 1, result);
        for (f, s) in fields {
            pb::bytes(&mut b, *f, s.as_bytes());
        }
        encode_packet(chan::MESSAGE, code::STREAMINFO_RSP, 0, &b)
    }

    pub fn timeout() -> io::Result<Vec<u8>> {
        Err(io::Error::new(ErrorKind::TimedOut, "poll"))
    }
}

#[cfg(test)]
mod tests {
    use super::fake::*;
    use super::*;

    fn packets(mut b: &[u8]) -> Vec<(Header, Vec<u8>)> {
        let mut v = Vec::new();
        while !b.is_empty() {
            let h = decode_header(b).unwrap();
            let end = HEADER_LEN + h.len as usize;
            v.push((h, b[HEADER_LEN..end].to_vec()));
            b = &b[end..];
        }
        v
    }

    const URL: &str = "ysproto://vtm.example:8554/live?dev=X&ssn=TOKEN123";

    #[test]
    fn header_roundtrip_and_rejects() {
        let p = encode_packet(chan::STREAM, 0x1234, 0xbeef, b"abc");
        assert_eq!(&p[..8], &[0x24, 1, 0, 3, 0xbe, 0xef, 0x12, 0x34]);
        assert_eq!(
            decode_header(&p).unwrap(),
            Header {
                channel: 1,
                len: 3,
                seq: 0xbeef,
                code: 0x1234
            }
        );
        assert_eq!(
            decode_header(&[0x23, 0, 0, 0, 0, 0, 0, 0]),
            Err(VtmError::BadMagic)
        );
        assert_eq!(
            decode_header(&[0x24, 9, 0, 0, 0, 0, 0, 0]),
            Err(VtmError::UnknownChannel(9))
        );
    }

    #[test]
    fn stream_info_request_matches_pyezviz_layout() {
        let b = stream_info_request(&Secret::new("u"), Some(&Secret::new("k")), Some(30));
        let mut want = vec![0x0a, 1, b'u', 0x12, 1, b'k', 0x1a, 15];
        want.extend_from_slice(CLIENT_VERSION.as_bytes());
        want.extend_from_slice(&[0x20, 0, 0x32, 15]);
        want.extend_from_slice(CLIENT_VERSION.as_bytes());
        want.extend_from_slice(&[0x40, 30]);
        assert_eq!(b, want);
        assert_eq!(keepalive_body(&Secret::new("s")), vec![0x0a, 1, b's']);
    }

    #[test]
    fn protobuf_parse_handles_all_wire_types_and_rejects_garbage() {
        let mut b = Vec::new();
        pb::uint(&mut b, 1, 300);
        b.extend_from_slice(&[0x11, 1, 2, 3, 4, 5, 6, 7, 8]); // field 2 fixed64
        b.extend_from_slice(&[0x1d, 1, 0, 0, 0]); // field 3 fixed32
        pb::bytes(&mut b, 4, b"x");
        let f = pb::fields(&b).unwrap();
        assert_eq!(f[0], (1, pb::Val::Int(300)));
        assert_eq!(f[2], (3, pb::Val::Int(1)));
        assert_eq!(f[3], (4, pb::Val::Bytes(b"x".to_vec())));
        assert_eq!(pb::fields(&[0x0a, 5, 1]), Err(VtmError::Protobuf));
        assert_eq!(pb::fields(&[0x0b]), Err(VtmError::Protobuf));
        assert_eq!(pb::fields(&[0x08, 0xff]), Err(VtmError::Protobuf));
    }

    #[test]
    fn url_endpoint_parses_hosts() {
        let e = |s: &str| url_endpoint(&Secret::new(s));
        assert_eq!(e(URL).unwrap(), ("vtm.example".into(), 8554));
        assert_eq!(
            e("ysproto://[2001:db8::1]:8554/live").unwrap(),
            ("2001:db8::1".into(), 8554)
        );
        assert_eq!(e("rtsp://h:1/x"), Err(VtmError::BadUrl));
        assert_eq!(e("ysproto://h/x"), Err(VtmError::BadUrl));
    }

    #[test]
    fn start_follows_redirect_then_streams_and_answers_keepalive() {
        let mut net = FakeNet::default();
        net.scripts.push_back(vec![
            Ok(encode_packet(
                chan::MESSAGE,
                code::STREAMINFO_NOTIFY,
                0,
                b"",
            )),
            Ok(rsp(
                &[
                    (7, "ysproto://vtm2.ezvizlife.com:9000/live?ssn=T2"),
                    (5, "KEY456"),
                ],
                5,
            )),
        ]);
        let mut media = encode_packet(chan::STREAM, 0, 0, &[0, 0, 1, 0xba]);
        media.extend(encode_packet(chan::MESSAGE, code::KEEPALIVE_REQ, 0, b""));
        media.extend(encode_packet(chan::PLAYBACK, 0, 0, b"ignored-in-live"));
        media.extend(encode_packet(chan::STREAM, 0, 0, b"more"));
        // Split a packet across reads to check reassembly.
        let (a, b) = media.split_at(5);
        net.scripts.push_back(vec![
            Ok(rsp(&[(4, "SSN789"), (3, "SU1LSA==")], 0)),
            Ok(a.to_vec()),
            timeout(),
            Ok(b.to_vec()),
        ]);
        let log = net.log.clone();
        let mut c = Client::new(net, false);
        c.keepalive = Duration::from_secs(3600);
        let info = c
            .start(&Secret::new(URL), None, Duration::from_secs(5))
            .unwrap();
        assert_eq!(info.streamhead.as_deref(), Some("SU1LSA=="));
        assert_eq!(c.counters.redirects, 1);
        assert_eq!(c.next_event().unwrap(), Event::Idle);
        assert_eq!(c.next_event().unwrap(), Event::Media(vec![0, 0, 1, 0xba]));
        assert_eq!(c.next_event().unwrap(), Event::Media(b"more".to_vec()));
        assert_eq!(c.next_event().unwrap(), Event::Eof);

        let log = log.borrow();
        assert_eq!((log[0].0.as_str(), log[0].1), ("vtm.example", 8554));
        assert_eq!((log[1].0.as_str(), log[1].1), ("vtm2.ezvizlife.com", 9000));
        let sent = packets(&log[1].2.borrow());
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[0].0.code, code::STREAMINFO_REQ);
        let req = pb::fields(&sent[0].1).unwrap();
        assert_eq!(
            req[0],
            (
                1,
                pb::Val::Bytes(b"ysproto://vtm2.ezvizlife.com:9000/live?ssn=T2".to_vec())
            )
        );
        assert_eq!(req[1], (2, pb::Val::Bytes(b"KEY456".to_vec())));
        assert_eq!((sent[1].0.code, sent[1].0.seq), (code::KEEPALIVE_RSP, 1));
        assert_eq!(sent[1].1, keepalive_body(&Secret::new("SSN789")));
        // Only the three allowed message codes ever leave the client.
        for (_, _, w) in log.iter() {
            for (h, _) in packets(&w.borrow()) {
                assert!(
                    [
                        code::STREAMINFO_REQ,
                        code::KEEPALIVE_REQ,
                        code::KEEPALIVE_RSP
                    ]
                    .contains(&h.code)
                );
            }
        }
    }

    #[test]
    fn periodic_keepalive_is_sent() {
        let mut net = FakeNet::default();
        net.scripts
            .push_back(vec![Ok(rsp(&[(4, "SSN789")], 0)), timeout()]);
        let log = net.log.clone();
        let mut c = Client::new(net, false);
        c.start(&Secret::new(URL), None, Duration::from_secs(5))
            .unwrap();
        c.keepalive = Duration::ZERO;
        assert_eq!(c.next_event().unwrap(), Event::Idle);
        let sent = packets(&log.borrow()[0].2.borrow());
        assert_eq!(sent[1].0.code, code::KEEPALIVE_REQ);
        assert_eq!(c.counters.keepalives_sent, 1);
    }

    #[test]
    fn playback_channel_trailer_and_errors() {
        let mut net = FakeNet::default();
        let mut s = vec![Ok(rsp(&[(4, "S")], 0))];
        let mut m = encode_packet(chan::PLAYBACK, 0, 0, b"pb");
        m.extend_from_slice(&PLAYBACK_TRAILER);
        s.push(Ok(m));
        net.scripts.push_back(s);
        let mut c = Client::new(net, true);
        c.start(&Secret::new(URL), None, Duration::from_secs(5))
            .unwrap();
        assert_eq!(c.next_event().unwrap(), Event::Media(b"pb".to_vec()));
        assert_eq!(c.next_event().unwrap(), Event::Eof);

        // Failure result without redirect fields.
        let mut net = FakeNet::default();
        net.scripts.push_back(vec![Ok(rsp(&[], 2009))]);
        let mut c = Client::new(net, false);
        assert_eq!(
            c.start(&Secret::new(URL), None, Duration::from_secs(5))
                .unwrap_err(),
            VtmError::StreamInfo(2009)
        );

        // Close mid-packet; encrypted transport.
        let mut net = FakeNet::default();
        net.scripts.push_back(vec![
            Ok(rsp(&[], 0)),
            Ok(encode_packet(chan::STREAM, 0, 0, b"abcdef")[..10].to_vec()),
        ]);
        let mut c = Client::new(net, false);
        c.start(&Secret::new(URL), None, Duration::from_secs(5))
            .unwrap();
        assert_eq!(c.next_event(), Err(VtmError::Truncated));
        let mut net = FakeNet::default();
        net.scripts.push_back(vec![
            Ok(rsp(&[], 0)),
            Ok(encode_packet(chan::ENC_STREAM, 0, 0, b"x")),
        ]);
        let mut c = Client::new(net, false);
        c.start(&Secret::new(URL), None, Duration::from_secs(5))
            .unwrap();
        assert_eq!(c.next_event(), Err(VtmError::EncryptedTransport));
    }

    #[test]
    fn stream_info_debug_redacts_session_fields() {
        let mut b = Vec::new();
        pb::uint(&mut b, 1, 0);
        for (f, s) in [
            (4, "SSNSECRET"),
            (5, "KEYSECRET"),
            (7, "ysproto://h:1/x?ssn=TOKSECRET"),
        ] {
            pb::bytes(&mut b, f, s.as_bytes());
        }
        let d = format!("{:?}", parse_stream_info(&b).unwrap());
        assert!(!d.contains("SECRET"), "{d}");
        assert!(!format!("{}", VtmError::StreamInfo(1)).contains("SECRET"));
    }

    #[test]
    fn redirect_policy_refuses_local_and_private_targets() {
        for h in [
            "127.0.0.1",
            "127.1.2.3",
            "10.0.0.1",
            "172.16.0.9",
            "192.168.1.1",
            "169.254.169.254",
            "0.0.0.0",
            "100.64.0.1",
            "224.0.0.1",
            "255.255.255.255",
            "::1",
            "::",
            "fe80::1",
            "fd00::1",
            "ff02::1",
            "::ffff:127.0.0.1",
            "::ffff:10.0.0.1",
            "localhost",
            "LOCALHOST",
            "localhost.",
            "foo.localhost",
            "printer.local",
            "intranet",
            "2130706433",
            "0x7f.1",
            "vtm.example",
            "vtm.ezvizlife.com.evil.com",
            "evilezvizlife.com",
            "-a.ezvizlife.com",
            "a..ezvizlife.com",
            "",
        ] {
            assert!(!redirect_host_allowed(h), "{h:?} must be refused");
        }
    }

    #[test]
    fn redirect_policy_accepts_public_literals_and_ezviz_hosts() {
        for h in [
            "8.8.8.8",
            // Just outside the documentation and benchmarking blocks, so the edges of the
            // non-public ranges are checked without naming a real relay address.
            "192.0.3.1",
            "198.51.101.1",
            "198.20.0.1",
            "203.0.114.1",
            "2001:db9::1",
            "2606:4700:4700::1111",
            "vtmgeo.ezvizlife.com",
            "a.b.ezvizru.com",
            "VTM.EzvizLife.com",
        ] {
            assert!(redirect_host_allowed(h), "{h:?} must be accepted");
        }
    }

    #[test]
    fn start_refuses_a_redirect_to_an_internal_host_and_never_connects() {
        for target in [
            "ysproto://127.0.0.1:9000/live?ssn=T2",
            "ysproto://10.0.0.1:9000/live?ssn=T2",
            "ysproto://192.168.1.1:9000/live?ssn=T2",
            "ysproto://[::1]:9000/live?ssn=T2",
            "ysproto://localhost:9000/live?ssn=T2",
        ] {
            let mut net = FakeNet::default();
            net.scripts
                .push_back(vec![Ok(rsp(&[(7, target), (5, "KEY456")], 5))]);
            // A second script would be consumed only if the redirect were followed.
            net.scripts.push_back(vec![Ok(rsp(&[(4, "SSN789")], 0))]);
            let log = net.log.clone();
            let mut c = Client::new(net, false);
            let r = c
                .start(&Secret::new(URL), None, Duration::from_secs(5))
                .map(|_| ());
            assert_eq!(r, Err(VtmError::RedirectRefused), "{target}");
            assert_eq!(
                log.borrow().len(),
                1,
                "{target}: the relay token was re-sent"
            );
            assert_eq!(c.counters.redirects, 0);
        }
    }
}
