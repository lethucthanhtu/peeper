//! The RTSP side of talk: probe for a backchannel, then send microphone audio on it.
//!
//! Each push-to-talk press opens its own RTSP session (DESCRIBE with
//! `Require: www.onvif.org/ver20/backchannel`, SETUP of the `a=sendonly` track over TCP,
//! PLAY) next to the tile's viewing session, and tears it down on release. RTP goes
//! interleaved on that TCP connection; retina writes the header and the RTCP sender
//! reports, and keeps the session alive while its stream side is polled. Nothing is sent
//! while the button is up because the session does not exist then.

use std::fmt;
use std::sync::Arc;

use futures::{SinkExt, StreamExt};
use retina::client::{
    Credentials, Session, SessionOptions, SetupOptions, StreamDirection, TcpTransportOptions,
    Transport,
};
use retina::rtp::SendingPacket;
use secrecy::{ExposeSecret, SecretString};
use tokio::sync::{oneshot, watch};
use url::Url;

use super::TalkCodec;
use super::capture::{MicError, Microphone};
use super::packetizer::Packetizer;
use super::sdp::{Backchannel, backchannels};

/// Where to talk. Built from the tile's RTSP source; the secret never reaches a log.
#[derive(Clone)]
pub struct TalkTarget {
    pub url: Url,
    pub username: Option<String>,
    pub secret: Option<SecretString>,
    pub lenient: bool,
}

impl fmt::Debug for TalkTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TalkTarget")
            .field("host", &self.url.host_str())
            .field("auth", &self.secret.is_some())
            .finish_non_exhaustive()
    }
}

impl TalkTarget {
    fn options(&self) -> SessionOptions {
        let creds = self.secret.as_ref().map(|p| Credentials {
            username: self.username.clone().unwrap_or_default(),
            password: p.expose_secret().to_owned(),
        });
        crate::pipeline::demux::options(creds, self.lenient)
            .0
            .backchannel(true)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TalkError {
    /// The camera answered 551 or offered no backchannel CamDeck can encode.
    Unsupported,
    /// 401 or 403.
    Auth,
    Mic(MicError),
    Rtsp(String),
}

impl fmt::Display for TalkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TalkError::Unsupported => f.write_str("camera offers no supported backchannel"),
            TalkError::Auth => f.write_str("camera refused the credentials"),
            TalkError::Mic(e) => e.fmt(f),
            TalkError::Rtsp(why) => write!(f, "rtsp: {why}"),
        }
    }
}

impl std::error::Error for TalkError {}

impl TalkError {
    fn from_retina(e: &retina::Error) -> TalkError {
        match e.status_code() {
            Some(551) => TalkError::Unsupported,
            Some(401 | 403) => TalkError::Auth,
            _ => TalkError::Rtsp(e.to_string()),
        }
    }
}

/// What the camera offers for talk.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Probe {
    /// Every `a=sendonly` audio track; empty when the camera answered 551.
    pub backchannels: Vec<Backchannel>,
}

impl Probe {
    /// The first track CamDeck can encode for, with its codec.
    pub fn usable(&self) -> Option<(&Backchannel, TalkCodec)> {
        self.backchannels
            .iter()
            .find_map(|b| b.codec().map(|c| (b, c)))
    }

    /// The per-device `talk` capability.
    pub fn talk(&self) -> bool {
        self.usable().is_some()
    }
}

/// DESCRIBE with the backchannel requirement and lists what the camera offers. Read-only:
/// no SETUP, no PLAY.
pub async fn probe(target: &TalkTarget) -> Result<Probe, TalkError> {
    match Session::describe(target.url.clone(), target.options()).await {
        Ok(s) => Ok(Probe {
            backchannels: backchannels(&String::from_utf8_lossy(s.sdp())),
        }),
        Err(e) => match TalkError::from_retina(&e) {
            TalkError::Unsupported => Ok(Probe::default()),
            other => Err(other),
        },
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TalkStatus {
    /// Opening the microphone and the RTSP session.
    Connecting,
    Talking,
    /// Stopped by the caller.
    Ended,
    Failed(TalkError),
}

/// A running talk. Dropping it stops sending and tears the session down.
pub struct TalkHandle {
    status: watch::Receiver<TalkStatus>,
    _stop: oneshot::Sender<()>,
}

impl TalkHandle {
    pub fn status(&self) -> TalkStatus {
        self.status.borrow().clone()
    }

    /// Waits for the next status change; `None` once the task is gone.
    pub async fn changed(&mut self) -> Option<TalkStatus> {
        self.status.changed().await.ok()?;
        Some(self.status())
    }
}

/// Starts talking on the current tokio runtime.
pub fn start(target: TalkTarget, mic: Arc<dyn Microphone>) -> TalkHandle {
    let (tx, rx) = watch::channel(TalkStatus::Connecting);
    let (stop_tx, stop_rx) = oneshot::channel();
    tokio::spawn(async move {
        let end = run(&target, mic, stop_rx, &tx).await;
        let status = match end {
            Ok(()) => TalkStatus::Ended,
            Err(e) => {
                tracing::info!(error = %e, "talk stopped");
                TalkStatus::Failed(e)
            }
        };
        let _ = tx.send(status);
    });
    TalkHandle {
        status: rx,
        _stop: stop_tx,
    }
}

async fn run(
    target: &TalkTarget,
    mic: Arc<dyn Microphone>,
    mut stop: oneshot::Receiver<()>,
    status: &watch::Sender<TalkStatus>,
) -> Result<(), TalkError> {
    let mut mic = tokio::task::spawn_blocking(move || mic.open())
        .await
        .map_err(|e| TalkError::Mic(MicError::Failed(e.to_string())))?
        .map_err(TalkError::Mic)?;

    let mut session = Session::describe(target.url.clone(), target.options())
        .await
        .map_err(|e| TalkError::from_retina(&e))?;
    let offered = backchannels(&String::from_utf8_lossy(session.sdp()));
    let (index, codec) = offered
        .iter()
        .filter(|b| {
            session
                .streams()
                .get(b.media_index)
                .is_some_and(|s| s.direction() == StreamDirection::Sending)
        })
        .find_map(|b| b.codec().map(|c| (b.media_index, c)))
        .ok_or(TalkError::Unsupported)?;
    session
        .setup(
            index,
            SetupOptions::default().transport(Transport::Tcp(TcpTransportOptions::default())),
        )
        .await
        .map_err(|e| TalkError::from_retina(&e))?;
    let (_, play) = crate::pipeline::demux::options(None, target.lenient);
    let playing = session
        .play(play)
        .await
        .map_err(|e| TalkError::from_retina(&e))?;
    let (mut sink, mut incoming) = Box::pin(playing).split();
    let _ = status.send(TalkStatus::Talking);
    tracing::debug!(codec = codec.name(), "talk started");

    let mut packets = Packetizer::new(codec);
    loop {
        tokio::select! {
            _ = &mut stop => return Ok(()),
            // Polling the receive side answers RTCP and sends retina's keepalives.
            item = incoming.next() => match item {
                Some(Ok(_)) => {}
                Some(Err(e)) => return Err(TalkError::from_retina(&e)),
                None => return Err(TalkError::Rtsp("session ended".into())),
            },
            chunk = mic.rx.recv() => {
                let Some(chunk) = chunk else {
                    return Err(TalkError::Mic(MicError::Failed("capture ended".into())));
                };
                for f in packets.push(&chunk) {
                    let p = SendingPacket::new(index, f.timestamp, f.payload).mark(f.marker);
                    sink.feed(p).await.map_err(|e| TalkError::from_retina(&e))?;
                }
                sink.flush().await.map_err(|e| TalkError::from_retina(&e))?;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};
    use tokio::sync::mpsc;

    use super::*;
    use crate::talk::capture::MicStream;

    const SDP: &str = "v=0\r\no=- 1 1 IN IP4 127.0.0.1\r\ns=Media\r\nt=0 0\r\n\
        m=video 0 RTP/AVP 96\r\na=rtpmap:96 H264/90000\r\na=control:trackID=1\r\n\
        m=audio 0 RTP/AVP 0\r\na=rtpmap:0 PCMU/8000\r\na=control:trackID=3\r\na=sendonly\r\n";

    /// A request as the fake server saw it.
    #[derive(Debug)]
    struct Req {
        method: String,
        require: Option<String>,
    }

    /// What the fake server records.
    #[derive(Debug, Default)]
    struct Seen {
        requests: Vec<Req>,
        /// RTP packets on channel 0.
        rtp: Vec<Vec<u8>>,
    }

    /// An in-process RTSP server for one connection. `describe` is the raw status line and
    /// body to answer DESCRIBE with. Stops after `want_rtp` RTP packets or EOF.
    async fn fake_server(
        describe: &'static str,
        sdp: &'static str,
        want_rtp: usize,
    ) -> (Url, tokio::task::JoinHandle<Seen>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = Url::parse(&format!(
            "rtsp://{}/Streaming/Channels/101",
            listener.local_addr().unwrap()
        ))
        .unwrap();
        let base = url.to_string();
        let task = tokio::spawn(async move {
            let (mut s, _) = listener.accept().await.unwrap();
            let mut seen = Seen::default();
            let mut buf = Vec::new();
            loop {
                if seen.rtp.len() >= want_rtp {
                    return seen;
                }
                match next_item(&mut s, &mut buf).await {
                    None => return seen,
                    Some(Item::Data(0, d)) => seen.rtp.push(d),
                    Some(Item::Data(..)) => {}
                    Some(Item::Request(head)) => {
                        let (method, cseq, require) = parse(&head);
                        let reply = match method.as_str() {
                            "DESCRIBE" if !describe.starts_with("200") => {
                                format!("RTSP/1.0 {describe}\r\nCSeq: {cseq}\r\n\r\n")
                            }
                            "DESCRIBE" => format!(
                                "RTSP/1.0 200 OK\r\nCSeq: {cseq}\r\nContent-Base: {base}/\r\n\
                                 Content-Type: application/sdp\r\nContent-Length: {}\r\n\r\n{sdp}",
                                sdp.len()
                            ),
                            "SETUP" => format!(
                                "RTSP/1.0 200 OK\r\nCSeq: {cseq}\r\n\
                                 Transport: RTP/AVP/TCP;unicast;interleaved=0-1;ssrc=1234ABCD\r\n\
                                 Session: 12345678;timeout=60\r\n\r\n"
                            ),
                            _ => format!(
                                "RTSP/1.0 200 OK\r\nCSeq: {cseq}\r\nSession: 12345678\r\n\r\n"
                            ),
                        };
                        seen.requests.push(Req { method, require });
                        s.write_all(reply.as_bytes()).await.unwrap();
                    }
                }
            }
        });
        (url, task)
    }

    enum Item {
        Request(String),
        Data(u8, Vec<u8>),
    }

    /// Reads one interleaved frame or one request head (clients send no bodies here).
    async fn next_item(s: &mut TcpStream, buf: &mut Vec<u8>) -> Option<Item> {
        loop {
            if buf.first() == Some(&b'$') && buf.len() >= 4 {
                let len = usize::from(u16::from_be_bytes([buf[2], buf[3]]));
                if buf.len() >= 4 + len {
                    let ch = buf[1];
                    let data = buf[4..4 + len].to_vec();
                    buf.drain(..4 + len);
                    return Some(Item::Data(ch, data));
                }
            } else if let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                let head = String::from_utf8_lossy(&buf[..end]).into_owned();
                buf.drain(..end + 4);
                return Some(Item::Request(head));
            }
            let mut chunk = [0u8; 4096];
            let n = s.read(&mut chunk).await.ok()?;
            if n == 0 {
                return None;
            }
            buf.extend_from_slice(&chunk[..n]);
        }
    }

    fn parse(head: &str) -> (String, String, Option<String>) {
        let mut lines = head.lines();
        let method = lines
            .next()
            .and_then(|l| l.split(' ').next())
            .unwrap_or_default()
            .to_owned();
        let (mut cseq, mut require) = (String::new(), None);
        for l in lines {
            if let Some((k, v)) = l.split_once(':') {
                match k.trim().to_ascii_lowercase().as_str() {
                    "cseq" => cseq = v.trim().to_owned(),
                    "require" => require = Some(v.trim().to_owned()),
                    _ => {}
                }
            }
        }
        (method, cseq, require)
    }

    fn target(url: Url) -> TalkTarget {
        TalkTarget {
            url,
            username: Some("admin".into()),
            secret: Some(SecretString::from("fake-password")),
            lenient: false,
        }
    }

    /// Hands out 1000 silent samples (6 packets), then keeps the stream open.
    struct FakeMic(std::sync::Mutex<Option<mpsc::Sender<Vec<f32>>>>);

    impl FakeMic {
        fn new() -> Arc<FakeMic> {
            Arc::new(FakeMic(std::sync::Mutex::new(None)))
        }
    }

    impl Microphone for FakeMic {
        fn open(&self) -> Result<MicStream, MicError> {
            let (tx, rx) = mpsc::channel(8);
            tx.try_send(vec![0.0; 1000]).unwrap();
            *self.0.lock().unwrap() = Some(tx);
            Ok(MicStream::new(rx, ()))
        }
    }

    struct NoMic;

    impl Microphone for NoMic {
        fn open(&self) -> Result<MicStream, MicError> {
            Err(MicError::Missing)
        }
    }

    #[tokio::test]
    async fn probe_sends_require_and_lists_the_backchannel() {
        let (url, server) = fake_server("200 OK", SDP, usize::MAX).await;
        let p = probe(&target(url)).await.unwrap();
        assert!(p.talk());
        assert_eq!(p.usable().unwrap().1, TalkCodec::Mulaw);
        let seen = server.await.unwrap();
        assert_eq!(seen.requests[0].method, "DESCRIBE");
        assert_eq!(
            seen.requests[0].require.as_deref(),
            Some("www.onvif.org/ver20/backchannel")
        );
        assert!(seen.requests.iter().all(|r| r.method != "SETUP"));
    }

    #[tokio::test]
    async fn probe_maps_551_to_no_talk_and_401_to_auth() {
        let (url, _s) = fake_server("551 Option not supported", SDP, usize::MAX).await;
        assert_eq!(probe(&target(url)).await.unwrap(), Probe::default());
        let (url, _s) = fake_server("403 Forbidden", SDP, usize::MAX).await;
        assert_eq!(probe(&target(url)).await.unwrap_err(), TalkError::Auth);
    }

    #[tokio::test]
    async fn talk_sends_interleaved_g711_rtp_on_the_backchannel() {
        let (url, server) = fake_server("200 OK", SDP, 6).await;
        let h = start(target(url), FakeMic::new());
        let seen = tokio::time::timeout(Duration::from_secs(10), server)
            .await
            .expect("server got 6 packets")
            .unwrap();
        let methods: Vec<_> = seen.requests.iter().map(|r| r.method.as_str()).collect();
        assert_eq!(methods, ["DESCRIBE", "SETUP", "PLAY"]);
        assert!(
            seen.requests
                .iter()
                .all(|r| r.require.as_deref() == Some("www.onvif.org/ver20/backchannel"))
        );
        let first = &seen.rtp[0];
        assert_eq!(first[0], 0x80, "RTP version 2, no padding/extension/CSRC");
        assert_eq!(first[1], 0x80, "marker set, payload type 0 (PCMU)");
        assert_eq!(first.len(), 12 + 160);
        assert!(first[12..].iter().all(|&b| b == 0xFF));
        let second = &seen.rtp[1];
        assert_eq!(second[1], 0x00, "no marker after the first packet");
        let seq = |p: &[u8]| u16::from_be_bytes([p[2], p[3]]);
        let ts = |p: &[u8]| u32::from_be_bytes([p[4], p[5], p[6], p[7]]);
        assert_eq!(seq(second), seq(first).wrapping_add(1));
        assert_eq!(ts(second), ts(first).wrapping_add(160));
        assert_eq!(first[8..12], second[8..12], "same SSRC");
        drop(h);
    }

    #[tokio::test]
    async fn missing_mic_fails_before_any_rtsp() {
        let (url, server) = fake_server("200 OK", SDP, usize::MAX).await;
        let mut h = start(target(url), Arc::new(NoMic));
        while h.status() == TalkStatus::Connecting {
            h.changed().await;
        }
        assert_eq!(
            h.status(),
            TalkStatus::Failed(TalkError::Mic(MicError::Missing))
        );
        server.abort();
    }

    #[tokio::test]
    async fn camera_without_sendonly_is_unsupported() {
        let sdp = "v=0\r\ns=x\r\nt=0 0\r\nm=video 0 RTP/AVP 96\r\na=rtpmap:96 H264/90000\r\n\
                   a=control:trackID=1\r\n";
        let (url, _s) = fake_server("200 OK", sdp, usize::MAX).await;
        let mut h = start(target(url), FakeMic::new());
        while h.status() == TalkStatus::Connecting {
            h.changed().await;
        }
        assert_eq!(h.status(), TalkStatus::Failed(TalkError::Unsupported));
    }

    #[tokio::test]
    async fn dropping_the_handle_tears_down() {
        let (url, server) = fake_server("200 OK", SDP, usize::MAX).await;
        // The test keeps the mic, and so its sender, alive.
        let mic = FakeMic::new();
        let mut h = start(target(url), mic.clone());
        while h.status() == TalkStatus::Connecting {
            h.changed().await;
        }
        assert_eq!(h.status(), TalkStatus::Talking);
        drop(h);
        // The server task ends only when the client closes the connection.
        let seen = tokio::time::timeout(Duration::from_secs(10), server)
            .await
            .expect("connection closed after drop")
            .unwrap();
        assert!(!seen.rtp.is_empty());
    }
}
