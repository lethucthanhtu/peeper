//! The RTSP side of talk: probe for a backchannel, then send microphone audio on it.
//!
//! Each push-to-talk press opens its own RTSP session (DESCRIBE with
//! `Require: www.onvif.org/ver20/backchannel`, SETUP of the `a=sendonly` track over TCP,
//! PLAY) next to the tile's viewing session, and tears it down on release. RTP goes
//! interleaved on that TCP connection; retina writes the header and the RTCP sender
//! reports, and keeps the session alive while its stream side is polled. Nothing is sent
//! while the button is up because the session does not exist then.

use std::fmt;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use futures::{SinkExt, StreamExt};
use retina::client::{
    Credentials, Session, SessionGroup, SessionOptions, SetupOptions, StreamDirection,
    TcpTransportOptions, TeardownPolicy, Transport,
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

/// Every talk session joins this group, so the next press can wait for the previous
/// session's TEARDOWN. The camera allows a single backchannel session at a time.
static GROUP: LazyLock<Arc<SessionGroup>> = LazyLock::new(|| Arc::new(SessionGroup::default()));

/// How long a new talk waits for earlier sessions to finish their TEARDOWN.
const TEARDOWN_WAIT: Duration = Duration::from_millis(500);

impl TalkTarget {
    fn options(&self) -> SessionOptions {
        let creds = self.secret.as_ref().map(|p| Credentials {
            username: self.username.clone().unwrap_or_default(),
            password: p.expose_secret().to_owned(),
        });
        crate::demux::options(creds, self.lenient)
            .0
            .backchannel(true)
            .session_group(GROUP.clone())
            .teardown(TeardownPolicy::Always)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TalkError {
    /// The camera answered 551 or offered no backchannel CamDeck can encode.
    Unsupported,
    /// 401 or 403.
    Auth,
    Mic(MicError),
    /// The camera answered in a way the RTSP client could not parse. The text names the
    /// RTSP stage and the kind of error only: no URL, address, credential or serial.
    Protocol(String),
    /// The camera closed or reset the connection. Same text rules as `Protocol`.
    Reset(String),
    Rtsp(String),
}

impl fmt::Display for TalkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TalkError::Unsupported => f.write_str("camera offers no supported backchannel"),
            TalkError::Auth => f.write_str("camera refused the credentials"),
            TalkError::Mic(e) => e.fmt(f),
            TalkError::Protocol(why) => write!(f, "rtsp protocol: {why}"),
            TalkError::Reset(why) => write!(f, "connection closed: {why}"),
            TalkError::Rtsp(why) => write!(f, "rtsp: {why}"),
        }
    }
}

impl std::error::Error for TalkError {}

/// The RTSP step a session is in, for diagnostics.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Describe,
    Setup,
    Play,
    /// Microphone audio flows.
    Sending,
}

impl Stage {
    fn name(self) -> &'static str {
        match self {
            Stage::Describe => "describe",
            Stage::Setup => "setup",
            Stage::Play => "play",
            Stage::Sending => "sending",
        }
    }
}

impl TalkError {
    /// Classifies a retina error. Retina's own text names peer addresses, so it is dropped:
    /// the new error carries only the stage and a fixed description.
    fn from_retina(e: &retina::Error, stage: Stage) -> TalkError {
        TalkError::classify(
            e.status_code(),
            e.is_framing_error(),
            e.io_error_kind(),
            stage,
        )
    }

    fn classify(
        status: Option<u16>,
        framing: bool,
        io: Option<std::io::ErrorKind>,
        stage: Stage,
    ) -> TalkError {
        use std::io::ErrorKind as K;
        let at = stage.name();
        match (status, io) {
            (Some(551), _) => TalkError::Unsupported,
            (Some(401 | 403), _) => TalkError::Auth,
            (Some(code), _) => TalkError::Rtsp(format!("{at}: status {code}")),
            (None, _) if framing => {
                TalkError::Protocol(format!("{at}: unexpected or malformed reply"))
            }
            (
                None,
                Some(K::ConnectionReset | K::ConnectionAborted | K::UnexpectedEof | K::BrokenPipe),
            ) => TalkError::Reset(format!("at {at}")),
            (None, Some(kind)) => TalkError::Rtsp(format!("{at}: i/o error ({kind})")),
            (None, None) => TalkError::Rtsp(format!("{at}: failed")),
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
        Err(e) => match TalkError::from_retina(&e, Stage::Describe) {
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
        let mut stage = Stage::Describe;
        let end = run(&target, mic, stop_rx, &tx, &mut stage).await;
        let status = match end {
            Ok(()) => TalkStatus::Ended,
            Err(e) => {
                tracing::info!(stage = stage.name(), error = %e, "talk stopped");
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
    stage: &mut Stage,
) -> Result<(), TalkError> {
    let mut mic = tokio::task::spawn_blocking(move || mic.open())
        .await
        .map_err(|e| TalkError::Mic(MicError::Failed(e.to_string())))?
        .map_err(TalkError::Mic)?;

    // The previous press may still be sending its TEARDOWN. Wait a moment so the camera has
    // freed its backchannel; a slow or failed teardown must not block this one.
    if tokio::time::timeout(TEARDOWN_WAIT, GROUP.await_teardown())
        .await
        .is_err()
    {
        tracing::debug!("earlier talk teardown still pending");
    }
    tracing::debug!(stage = stage.name(), "talk stage");
    let mut session = Session::describe(target.url.clone(), target.options())
        .await
        .map_err(|e| TalkError::from_retina(&e, Stage::Describe))?;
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
    *stage = Stage::Setup;
    tracing::debug!(stage = stage.name(), "talk stage");
    session
        .setup(
            index,
            SetupOptions::default().transport(Transport::Tcp(TcpTransportOptions::default())),
        )
        .await
        .map_err(|e| TalkError::from_retina(&e, Stage::Setup))?;
    let (_, play) = crate::demux::options(None, target.lenient);
    *stage = Stage::Play;
    tracing::debug!(stage = stage.name(), "talk stage");
    let playing = session
        .play(play)
        .await
        .map_err(|e| TalkError::from_retina(&e, Stage::Play))?;
    let (mut sink, mut incoming) = Box::pin(playing).split();
    *stage = Stage::Sending;
    tracing::debug!(stage = stage.name(), "talk stage");
    let _ = status.send(TalkStatus::Talking);
    tracing::debug!(codec = codec.name(), "talk started");

    let mut packets = Packetizer::new(codec);
    loop {
        tokio::select! {
            _ = &mut stop => return Ok(()),
            // Polling the receive side answers RTCP and sends retina's keepalives.
            item = incoming.next() => match item {
                Some(Ok(_)) => {}
                Some(Err(e)) => return Err(TalkError::from_retina(&e, Stage::Sending)),
                None => return Err(TalkError::Reset("sending: session ended".into())),
            },
            chunk = mic.rx.recv() => {
                let Some(chunk) = chunk else {
                    return Err(TalkError::Mic(MicError::Failed("capture ended".into())));
                };
                for f in packets.push(&chunk) {
                    let p = SendingPacket::new(index, f.timestamp, f.payload).mark(f.marker);
                    sink.feed(p).await.map_err(|e| TalkError::from_retina(&e, Stage::Sending))?;
                }
                sink.flush().await.map_err(|e| TalkError::from_retina(&e, Stage::Sending))?;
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
        authorization: bool,
    }

    /// What the fake server records.
    #[derive(Debug, Default)]
    struct Seen {
        requests: Vec<Req>,
        /// RTP packets on channel 0.
        rtp: Vec<Vec<u8>>,
    }

    impl Seen {
        fn methods(&self) -> Vec<&str> {
            self.requests.iter().map(|r| r.method.as_str()).collect()
        }
    }

    /// How the fake server answers. `describe` is the raw status line to answer DESCRIBE
    /// with ("200 OK" serves `sdp`). Stops after `want_rtp` RTP packets or EOF.
    #[derive(Clone, Copy)]
    struct Script {
        describe: &'static str,
        sdp: &'static str,
        want_rtp: usize,
        /// Status line of the PLAY reply.
        play_status: &'static str,
        /// Extra header lines for the PLAY reply, each ending in CRLF.
        play_headers: &'static str,
        /// Answer the first DESCRIBE with a Digest 401 challenge.
        challenge: bool,
        /// Close the connection on receiving the n-th DESCRIBE (1-based), without a reply.
        close_on_describe: Option<usize>,
    }

    impl Script {
        fn new(want_rtp: usize) -> Script {
            Script {
                describe: "200 OK",
                sdp: SDP,
                want_rtp,
                play_status: "200 OK",
                play_headers: "",
                challenge: false,
                close_on_describe: None,
            }
        }
    }

    async fn fake_server(
        describe: &'static str,
        sdp: &'static str,
        want_rtp: usize,
    ) -> (Url, tokio::task::JoinHandle<Seen>) {
        fake_server_with(Script {
            describe,
            sdp,
            ..Script::new(want_rtp)
        })
        .await
    }

    /// An in-process RTSP server for one connection.
    async fn fake_server_with(script: Script) -> (Url, tokio::task::JoinHandle<Seen>) {
        let Script {
            describe,
            sdp,
            want_rtp,
            play_status,
            play_headers,
            challenge,
            close_on_describe,
        } = script;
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
            let mut describes = 0;
            loop {
                if seen.rtp.len() >= want_rtp {
                    return seen;
                }
                match next_item(&mut s, &mut buf).await {
                    None => return seen,
                    Some(Item::Data(0, d)) => seen.rtp.push(d),
                    Some(Item::Data(..)) => {}
                    Some(Item::Request(head)) => {
                        let (method, cseq, require, authorization) = parse(&head);
                        if method == "DESCRIBE" {
                            describes += 1;
                        }
                        let closing = method == "DESCRIBE" && close_on_describe == Some(describes);
                        seen.requests.push(Req {
                            method: method.clone(),
                            require,
                            authorization,
                        });
                        if closing {
                            return seen;
                        }
                        let reply = match method.as_str() {
                            "DESCRIBE" if challenge && !authorization => format!(
                                "RTSP/1.0 401 Unauthorized\r\nCSeq: {cseq}\r\n\
                                 WWW-Authenticate: Digest realm=\"fake\", \
                                 nonce=\"0123456789abcdef\", algorithm=MD5, qop=\"auth\"\r\n\r\n"
                            ),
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
                            "PLAY" => format!(
                                "RTSP/1.0 {play_status}\r\nCSeq: {cseq}\r\n\
                                 Session: 12345678\r\n{play_headers}\r\n"
                            ),
                            _ => format!(
                                "RTSP/1.0 200 OK\r\nCSeq: {cseq}\r\nSession: 12345678\r\n\r\n"
                            ),
                        };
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

    fn parse(head: &str) -> (String, String, Option<String>, bool) {
        let mut lines = head.lines();
        let method = lines
            .next()
            .and_then(|l| l.split(' ').next())
            .unwrap_or_default()
            .to_owned();
        let (mut cseq, mut require, mut authorization) = (String::new(), None, false);
        for l in lines {
            if let Some((k, v)) = l.split_once(':') {
                match k.trim().to_ascii_lowercase().as_str() {
                    "cseq" => cseq = v.trim().to_owned(),
                    "require" => require = Some(v.trim().to_owned()),
                    "authorization" => authorization = true,
                    _ => {}
                }
            }
        }
        (method, cseq, require, authorization)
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
        assert_eq!(
            seen.methods().last(),
            Some(&"TEARDOWN"),
            "the release sends TEARDOWN before the connection closes"
        );
    }

    /// Waits until the handle leaves `Connecting`, for at most `limit`.
    async fn settled(h: &mut TalkHandle, limit: Duration) -> TalkStatus {
        tokio::time::timeout(limit, async {
            while h.status() == TalkStatus::Connecting {
                h.changed().await;
            }
            h.status()
        })
        .await
        .expect("talk left Connecting in time")
    }

    /// A target with credentials that are obviously fake.
    fn fake_user_target(url: Url) -> TalkTarget {
        TalkTarget {
            url,
            username: Some("user".into()),
            secret: Some(SecretString::from("fake-pass")),
            lenient: false,
        }
    }

    /// An error text a user or a log may carry must name no address, URL or credential.
    fn assert_no_leak(e: &TalkError) {
        let text = e.to_string();
        for needle in ["127.0.0.1", "rtsp://", "user", "fake-pass", "Streaming"] {
            assert!(!text.contains(needle), "`{needle}` leaked into `{text}`");
        }
    }

    #[tokio::test]
    async fn play_with_empty_rtp_info_still_talks() {
        // The H8c's PLAY reply: an empty RTP-Info and a Date with two spaces.
        let (url, server) = fake_server_with(Script {
            play_headers: "RTP-Info: \r\nDate:  Mon, Jan 01 2001 00:00:00 GMT\r\n",
            ..Script::new(1)
        })
        .await;
        let mic = FakeMic::new();
        let mut h = start(target(url), mic.clone());
        assert_eq!(
            settled(&mut h, Duration::from_secs(5)).await,
            TalkStatus::Talking
        );
        let seen = tokio::time::timeout(Duration::from_secs(10), server)
            .await
            .expect("server got an RTP packet")
            .unwrap();
        assert_eq!(seen.methods(), ["DESCRIBE", "SETUP", "PLAY"]);
        assert_eq!(seen.rtp.len(), 1);
    }

    #[tokio::test]
    async fn play_with_normal_rtp_info_still_talks() {
        let (url, server) = fake_server_with(Script {
            play_headers: "RTP-Info: url=trackID=3;seq=1;rtptime=0\r\n",
            ..Script::new(1)
        })
        .await;
        let mic = FakeMic::new();
        let mut h = start(target(url), mic.clone());
        assert_eq!(
            settled(&mut h, Duration::from_secs(5)).await,
            TalkStatus::Talking
        );
        let seen = tokio::time::timeout(Duration::from_secs(10), server)
            .await
            .expect("server got an RTP packet")
            .unwrap();
        assert_eq!(seen.rtp.len(), 1);
    }

    #[tokio::test]
    async fn talk_authenticates_with_digest_and_keeps_require() {
        let (url, server) = fake_server_with(Script {
            challenge: true,
            ..Script::new(1)
        })
        .await;
        let mic = FakeMic::new();
        let mut h = start(fake_user_target(url), mic.clone());
        assert_eq!(
            settled(&mut h, Duration::from_secs(5)).await,
            TalkStatus::Talking
        );
        let seen = tokio::time::timeout(Duration::from_secs(10), server)
            .await
            .expect("server got an RTP packet")
            .unwrap();
        assert_eq!(seen.methods(), ["DESCRIBE", "DESCRIBE", "SETUP", "PLAY"]);
        assert!(!seen.requests[0].authorization);
        assert!(
            seen.requests[1].authorization,
            "the retry carries Authorization"
        );
        assert!(
            seen.requests
                .iter()
                .all(|r| r.require.as_deref() == Some("www.onvif.org/ver20/backchannel"))
        );
    }

    #[tokio::test]
    async fn failed_play_sends_teardown_before_closing() {
        let (url, server) = fake_server_with(Script {
            play_status: "454 Session Not Found",
            ..Script::new(usize::MAX)
        })
        .await;
        let mic = FakeMic::new();
        let mut h = start(target(url), mic.clone());
        let status = settled(&mut h, Duration::from_secs(5)).await;
        let TalkStatus::Failed(e) = status else {
            panic!("expected a failure, got {status:?}");
        };
        assert_no_leak(&e);
        // The server task ends when the client closes the connection.
        let seen = tokio::time::timeout(Duration::from_secs(5), server)
            .await
            .expect("connection closed after the failed PLAY")
            .unwrap();
        assert_eq!(seen.methods(), ["DESCRIBE", "SETUP", "PLAY", "TEARDOWN"]);
    }

    #[tokio::test]
    async fn reset_after_authenticated_describe_fails_cleanly() {
        let (url, _server) = fake_server_with(Script {
            challenge: true,
            close_on_describe: Some(2),
            ..Script::new(usize::MAX)
        })
        .await;
        let mic = FakeMic::new();
        let mut h = start(fake_user_target(url), mic.clone());
        let status = settled(&mut h, Duration::from_secs(1)).await;
        let TalkStatus::Failed(e) = status else {
            panic!("expected a failure, got {status:?}");
        };
        assert!(matches!(e, TalkError::Reset(_)), "{e:?}");
        assert!(e.to_string().contains("describe"), "{e}");
        assert_no_leak(&e);
    }

    #[tokio::test]
    async fn unparsable_play_reply_is_a_protocol_error() {
        let (url, _server) = fake_server_with(Script {
            play_headers: "this is not a header line\r\n",
            ..Script::new(usize::MAX)
        })
        .await;
        let mic = FakeMic::new();
        let mut h = start(fake_user_target(url), mic.clone());
        let status = settled(&mut h, Duration::from_secs(5)).await;
        let TalkStatus::Failed(e) = status else {
            panic!("expected a failure, got {status:?}");
        };
        assert!(matches!(e, TalkError::Protocol(_)), "{e:?}");
        assert!(e.to_string().contains("play"), "{e}");
        assert_no_leak(&e);
    }

    #[test]
    fn classify_maps_status_framing_and_io_errors() {
        use std::io::ErrorKind as K;
        let c = |status, framing, io| TalkError::classify(status, framing, io, Stage::Setup);
        assert_eq!(c(Some(551), false, None), TalkError::Unsupported);
        assert_eq!(c(Some(401), false, None), TalkError::Auth);
        assert_eq!(c(Some(403), false, None), TalkError::Auth);
        assert!(matches!(c(None, true, None), TalkError::Protocol(w) if w.contains("setup")));
        for kind in [
            K::ConnectionReset,
            K::ConnectionAborted,
            K::UnexpectedEof,
            K::BrokenPipe,
        ] {
            assert!(
                matches!(c(None, false, Some(kind)), TalkError::Reset(w) if w.contains("setup")),
                "{kind:?}"
            );
        }
        let other = c(Some(454), false, None);
        assert!(matches!(&other, TalkError::Rtsp(w) if w.contains("454") && w.contains("setup")));
        assert!(matches!(
            c(None, false, Some(K::ConnectionRefused)),
            TalkError::Rtsp(_)
        ));
        assert!(matches!(c(None, false, None), TalkError::Rtsp(_)));
    }
}
