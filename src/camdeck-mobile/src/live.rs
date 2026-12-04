//! Live video: one dedicated thread per stream pulls access units from the media layer and
//! hands them to the shell's `VideoSink`.
//!
//! The thread owns the whole life of a stream: it opens the source (on the engine's runtime, so
//! `stop` can cancel a slow connect), pumps events and reports the end. Stopping is cooperative.
//! `LiveStream::stop` sets a flag and then waits for a sink call that is already running, so
//! once it returns the sink gets no more calls. Called from inside a sink callback it cannot
//! wait for itself and returns at once; the thread then quits before the next call.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::ThreadId;
use std::time::Duration;

use camdeck_core::caps::Codec;
use camdeck_core::secret::SecretStore;
use camdeck_core::sync::lock;
use camdeck_core::traits::StreamSession;
use camdeck_media::live::{LiveEnd, LiveEvent, LiveSource, VideoFormat as MediaFormat, open_rtsp};
use futures::future::BoxFuture;
use std::panic::{AssertUnwindSafe, catch_unwind};
use tokio::runtime::Handle;
use tokio::sync::Notify;

use crate::error::EngineError;
use crate::types::{AccessUnit, StreamEnd, VideoCodec, VideoFormat, VideoSink};

/// How long the pump waits for one event; bounds how late it notices a stop.
const POLL: Duration = Duration::from_millis(200);

/// The pull side of a stream. The media `LiveSource` is the real one; tests script their own.
pub(crate) trait Frames: Send + 'static {
    fn next(&mut self, timeout: Duration) -> LiveEvent;
}

impl Frames for LiveSource {
    fn next(&mut self, timeout: Duration) -> LiveEvent {
        LiveSource::next(self, Some(timeout))
    }
}

/// An opened stream and what to run when it is over (closing a cloud session).
pub(crate) struct Connected {
    pub frames: Box<dyn Frames>,
    pub closer: Option<BoxFuture<'static, ()>>,
}

/// Opens the stream: resolves the camera, asks it for a session and connects to the source.
pub(crate) type Connect = BoxFuture<'static, Result<Connected, StreamEnd>>;

/// What the engine turns into tile states.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    /// The first access unit arrived.
    Live,
    /// The stream is over. `Stopped` also covers a stop requested by the shell.
    Ended(StreamEnd),
}

pub(crate) type Report = Arc<dyn Fn(Phase) + Send + Sync>;

/// A running live stream.
#[derive(uniffi::Object)]
pub struct LiveStream {
    inner: Arc<Inner>,
}

struct Inner {
    stopped: AtomicBool,
    /// Held while a sink call runs. `stop` takes it to wait for that call to finish.
    gate: Mutex<()>,
    cancel: Notify,
    pump: OnceLock<ThreadId>,
}

enum Delivery {
    Ok,
    /// The shell stopped the stream.
    Stopped,
    /// The sink panicked (a foreign callback threw).
    Panicked,
}

impl Inner {
    fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::SeqCst)
    }

    /// Runs one sink call unless the stream was stopped.
    fn deliver(&self, call: impl FnOnce()) -> Delivery {
        let _gate = lock(&self.gate);
        if self.is_stopped() {
            return Delivery::Stopped;
        }
        match catch_unwind(AssertUnwindSafe(call)) {
            Ok(()) => Delivery::Ok,
            Err(_) => Delivery::Panicked,
        }
    }

    fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
        self.cancel.notify_one();
        if self.pump.get() != Some(&std::thread::current().id()) {
            // Waits for a sink call in flight; none starts after the flag is set.
            drop(lock(&self.gate));
        }
    }
}

#[uniffi::export]
impl LiveStream {
    /// Idempotent. After it returns the sink gets no more calls.
    pub fn stop(&self) {
        self.inner.stop();
    }
}

impl Drop for LiveStream {
    fn drop(&mut self) {
        self.inner.stop();
    }
}

/// Starts the pump thread for a stream opened by `connect`.
pub(crate) fn spawn(
    handle: Handle,
    connect: Connect,
    sink: Arc<dyn VideoSink>,
    report: Report,
) -> Result<Arc<LiveStream>, EngineError> {
    let inner = Arc::new(Inner {
        stopped: AtomicBool::new(false),
        gate: Mutex::new(()),
        cancel: Notify::new(),
        pump: OnceLock::new(),
    });
    let thread_inner = inner.clone();
    std::thread::Builder::new()
        .name("camdeck-live".into())
        .spawn(move || pump(&handle, &thread_inner, connect, &*sink, &*report))
        .map_err(|e| EngineError::internal(format!("cannot start the stream thread: {e}")))?;
    Ok(Arc::new(LiveStream { inner }))
}

fn pump(
    handle: &Handle,
    inner: &Inner,
    connect: Connect,
    sink: &dyn VideoSink,
    report: &(dyn Fn(Phase) + Send + Sync),
) {
    let _ = inner.pump.set(std::thread::current().id());
    let connected = handle.block_on(async {
        tokio::select! {
            biased;
            () = inner.cancel.notified() => None,
            r = connect => Some(r),
        }
    });
    // `None`: the shell stopped the stream, so the sink hears nothing more.
    let (end, closer) = match connected {
        None => (None, None),
        Some(Err(end)) => (Some(end), None),
        Some(Ok(Connected { frames, closer })) => (pull(inner, frames, sink, report), closer),
    };
    if let Some(end) = end {
        // A stop that raced with the end wins: the delivery is skipped.
        let _ = inner.deliver(|| sink.on_end(end));
    }
    report(Phase::Ended(end.unwrap_or(StreamEnd::Stopped)));
    if let Some(closer) = closer {
        handle.spawn(closer);
    }
}

/// Moves events from the source to the sink until the stream ends or is stopped.
fn pull(
    inner: &Inner,
    mut frames: Box<dyn Frames>,
    sink: &dyn VideoSink,
    report: &(dyn Fn(Phase) + Send + Sync),
) -> Option<StreamEnd> {
    let mut live = false;
    loop {
        if inner.is_stopped() {
            return None;
        }
        let delivery = match frames.next(POLL) {
            LiveEvent::Timeout => continue,
            LiveEvent::End(end) => return Some(end_reason(&end)),
            LiveEvent::Format(f) => inner.deliver(|| sink.on_format(format_of(f))),
            LiveEvent::Unit(u) => {
                let d = inner.deliver(|| {
                    sink.on_access_unit(AccessUnit {
                        data: u.data,
                        pts_us: u.pts_us,
                        keyframe: u.keyframe,
                    });
                });
                if matches!(d, Delivery::Ok) && !live {
                    live = true;
                    report(Phase::Live);
                }
                d
            }
        };
        match delivery {
            Delivery::Ok => {}
            Delivery::Stopped => return None,
            Delivery::Panicked => {
                tracing::warn!("a video sink callback panicked");
                return Some(StreamEnd::Error);
            }
        }
    }
}

/// How a media-layer end reads to the shell.
pub(crate) fn end_reason(end: &LiveEnd) -> StreamEnd {
    match end {
        LiveEnd::Ended => StreamEnd::Stopped,
        LiveEnd::Status(401 | 403) => StreamEnd::AuthFailed,
        LiveEnd::Status(_) => StreamEnd::Offline,
        LiveEnd::Unsupported => StreamEnd::Unsupported,
        LiveEnd::Error(_) => StreamEnd::Error,
    }
}

fn format_of(f: MediaFormat) -> VideoFormat {
    VideoFormat {
        codec: match f.codec {
            Codec::H264 => VideoCodec::H264,
            Codec::H265 => VideoCodec::H265,
        },
        width: f.width,
        height: f.height,
        parameter_sets: f.parameter_sets,
    }
}

/// Connects to the RTSP source a provider handed out. Credentials come from the secret store
/// at connect time and never leave this function. Pipes (EZVIZ on Windows) and HTTP sources
/// do not exist on mobile.
pub(crate) async fn open_source(
    session: &StreamSession,
    secrets: &dyn SecretStore,
) -> Result<LiveSource, StreamEnd> {
    use camdeck_core::secret::{AuthSecret, SecretError};
    use camdeck_core::source::SourceDescriptor;

    let SourceDescriptor::Rtsp {
        url, auth, quirks, ..
    } = &session.source
    else {
        return Err(StreamEnd::Unsupported);
    };
    let (user, secret) = match auth {
        None => (None, None),
        Some(a) => match &a.secret {
            AuthSecret::Ephemeral(s) => (a.username.clone(), Some(s.clone())),
            AuthSecret::Ref(r) => match secrets.get(r) {
                Ok(s) => (a.username.clone(), Some(s)),
                // A LAN camera may have no password (ADR-0007, as camdeck_media::secret):
                // connect without credentials and let the camera answer.
                Err(SecretError::NotFound) if r.as_str().starts_with("lan/") => (None, None),
                // A secret the vault no longer has is a credential problem, not a network one.
                Err(_) => return Err(StreamEnd::AuthFailed),
            },
        },
    };
    open_rtsp(
        url.as_url().clone(),
        user.as_deref(),
        secret.as_ref(),
        quirks.lenient_sdp,
    )
    .await
    .map_err(|e| end_reason(&e))
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::atomic::AtomicUsize;
    use std::time::Instant;

    use camdeck_media::live::LiveUnit;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    use url::Url;

    use super::*;

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap()
    }

    fn wait_until(what: &str, pred: impl Fn() -> bool) {
        let start = Instant::now();
        while !pred() {
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "timed out: {what}"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn media_format() -> LiveEvent {
        LiveEvent::Format(MediaFormat {
            codec: Codec::H264,
            width: 1920,
            height: 1080,
            parameter_sets: vec![vec![0x67, 1], vec![0x68, 2]],
        })
    }

    fn unit(pts_us: i64) -> LiveEvent {
        LiveEvent::Unit(LiveUnit {
            data: vec![0, 0, 0, 1, 0x65],
            pts_us,
            keyframe: true,
        })
    }

    /// Plays the scripted events, then stays quiet (or goes on forever with `endless`).
    struct Script {
        events: VecDeque<LiveEvent>,
        endless: bool,
        pts: i64,
    }

    impl Script {
        fn of(events: Vec<LiveEvent>) -> Box<dyn Frames> {
            Box::new(Script {
                events: events.into(),
                endless: false,
                pts: 0,
            })
        }

        fn endless() -> Box<dyn Frames> {
            Box::new(Script {
                events: VecDeque::from([media_format()]),
                endless: true,
                pts: 0,
            })
        }
    }

    impl Frames for Script {
        fn next(&mut self, timeout: Duration) -> LiveEvent {
            if let Some(e) = self.events.pop_front() {
                return e;
            }
            if self.endless {
                std::thread::sleep(Duration::from_millis(1));
                self.pts += 1;
                return unit(self.pts);
            }
            std::thread::sleep(timeout.min(Duration::from_millis(10)));
            LiveEvent::Timeout
        }
    }

    type Hook = Box<dyn Fn() + Send + Sync>;

    #[derive(Default)]
    struct Recorder {
        log: Mutex<Vec<String>>,
        units: AtomicUsize,
        on_unit: Mutex<Option<Hook>>,
    }

    impl Recorder {
        fn log(&self) -> Vec<String> {
            lock(&self.log).clone()
        }
    }

    impl VideoSink for Recorder {
        fn on_format(&self, f: VideoFormat) {
            lock(&self.log).push(format!("format {:?} {}x{}", f.codec, f.width, f.height));
        }
        fn on_access_unit(&self, au: AccessUnit) {
            self.units.fetch_add(1, Ordering::SeqCst);
            lock(&self.log).push(format!("unit {}", au.pts_us));
            if let Some(hook) = lock(&self.on_unit).as_ref() {
                hook();
            }
        }
        fn on_end(&self, reason: StreamEnd) {
            lock(&self.log).push(format!("end {reason:?}"));
        }
    }

    #[derive(Default, Clone)]
    struct Phases(Arc<Mutex<Vec<Phase>>>);

    impl Phases {
        fn report(&self) -> Report {
            let inner = self.0.clone();
            Arc::new(move |p| lock(&inner).push(p))
        }
        fn seen(&self) -> Vec<Phase> {
            lock(&self.0).clone()
        }
    }

    fn connected(frames: Box<dyn Frames>) -> Connect {
        Box::pin(async move {
            Ok(Connected {
                frames,
                closer: None,
            })
        })
    }

    #[test]
    fn delivers_format_then_units_and_reports_the_end() {
        let rt = runtime();
        let sink = Arc::new(Recorder::default());
        let phases = Phases::default();
        let frames = Script::of(vec![
            media_format(),
            unit(0),
            unit(40_000),
            LiveEvent::End(LiveEnd::Status(404)),
        ]);
        let _stream = spawn(
            rt.handle().clone(),
            connected(frames),
            sink.clone(),
            phases.report(),
        )
        .unwrap();
        wait_until("end", || sink.log().iter().any(|l| l.starts_with("end")));
        assert_eq!(
            sink.log(),
            vec![
                "format H264 1920x1080",
                "unit 0",
                "unit 40000",
                "end Offline"
            ]
        );
        wait_until("phases", || phases.seen().len() == 2);
        assert_eq!(
            phases.seen(),
            vec![Phase::Live, Phase::Ended(StreamEnd::Offline)]
        );
    }

    #[test]
    fn a_failed_connect_ends_the_stream_without_frames() {
        let rt = runtime();
        let sink = Arc::new(Recorder::default());
        let phases = Phases::default();
        let connect: Connect = Box::pin(async { Err(StreamEnd::AuthFailed) });
        let _stream = spawn(rt.handle().clone(), connect, sink.clone(), phases.report()).unwrap();
        wait_until("end", || !sink.log().is_empty());
        assert_eq!(sink.log(), vec!["end AuthFailed"]);
        wait_until("phase", || !phases.seen().is_empty());
        assert_eq!(phases.seen(), vec![Phase::Ended(StreamEnd::AuthFailed)]);
    }

    #[test]
    fn stop_is_idempotent_and_the_sink_is_silent_after_it_returns() {
        let rt = runtime();
        let sink = Arc::new(Recorder::default());
        let phases = Phases::default();
        let stream = spawn(
            rt.handle().clone(),
            connected(Script::endless()),
            sink.clone(),
            phases.report(),
        )
        .unwrap();
        wait_until("units", || sink.units.load(Ordering::SeqCst) > 5);

        stream.stop();
        let frozen = sink.log();
        stream.stop();
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(sink.log(), frozen, "no sink call after stop returned");
        assert!(!frozen.iter().any(|l| l.starts_with("end")), "{frozen:?}");
        wait_until("phase", || !phases.seen().is_empty());
        assert_eq!(
            phases.seen().last(),
            Some(&Phase::Ended(StreamEnd::Stopped))
        );
    }

    #[test]
    fn stop_from_inside_a_sink_callback_does_not_deadlock() {
        let rt = runtime();
        let sink = Arc::new(Recorder::default());
        let slot: Arc<Mutex<Option<Arc<LiveStream>>>> = Arc::new(Mutex::new(None));
        let hook_slot = slot.clone();
        *lock(&sink.on_unit) = Some(Box::new(move || {
            if let Some(s) = lock(&hook_slot).clone() {
                s.stop();
            }
        }));
        let stream = spawn(
            rt.handle().clone(),
            connected(Script::endless()),
            sink.clone(),
            Phases::default().report(),
        )
        .unwrap();
        *lock(&slot) = Some(stream.clone());
        wait_until("first unit", || sink.units.load(Ordering::SeqCst) >= 1);
        // The callback stopped the stream: at most that one unit gets through.
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(sink.units.load(Ordering::SeqCst), 1);
        // A second stop from outside returns too.
        stream.stop();
        *lock(&slot) = None;
    }

    #[test]
    fn stop_waits_for_a_callback_in_flight() {
        let rt = runtime();
        let sink = Arc::new(Recorder::default());
        let entered = Arc::new(AtomicBool::new(false));
        let finished = Arc::new(AtomicBool::new(false));
        let (e, f) = (entered.clone(), finished.clone());
        *lock(&sink.on_unit) = Some(Box::new(move || {
            e.store(true, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(150));
            f.store(true, Ordering::SeqCst);
        }));
        let stream = spawn(
            rt.handle().clone(),
            connected(Script::endless()),
            sink.clone(),
            Phases::default().report(),
        )
        .unwrap();
        wait_until("callback running", || entered.load(Ordering::SeqCst));
        stream.stop();
        assert!(
            finished.load(Ordering::SeqCst),
            "stop returned mid-callback"
        );
    }

    #[test]
    fn stop_cancels_a_slow_connect() {
        let rt = runtime();
        let sink = Arc::new(Recorder::default());
        let phases = Phases::default();
        let connect: Connect = Box::pin(async {
            tokio::time::sleep(Duration::from_secs(3600)).await;
            Err(StreamEnd::Offline)
        });
        let stream = spawn(rt.handle().clone(), connect, sink.clone(), phases.report()).unwrap();
        stream.stop();
        wait_until("phase", || !phases.seen().is_empty());
        assert_eq!(phases.seen(), vec![Phase::Ended(StreamEnd::Stopped)]);
        assert!(sink.log().is_empty());
    }

    #[test]
    fn dropping_the_stream_stops_it() {
        let rt = runtime();
        let sink = Arc::new(Recorder::default());
        let phases = Phases::default();
        let stream = spawn(
            rt.handle().clone(),
            connected(Script::endless()),
            sink.clone(),
            phases.report(),
        )
        .unwrap();
        wait_until("units", || sink.units.load(Ordering::SeqCst) > 1);
        drop(stream);
        wait_until("phase", || {
            phases.seen().contains(&Phase::Ended(StreamEnd::Stopped))
        });
    }

    #[test]
    fn the_closer_runs_when_the_stream_is_over() {
        let rt = runtime();
        let closed = Arc::new(AtomicBool::new(false));
        let flag = closed.clone();
        let sink = Arc::new(Recorder::default());
        let connect: Connect = Box::pin(async move {
            Ok(Connected {
                frames: Script::of(vec![LiveEvent::End(LiveEnd::Ended)]),
                closer: Some(Box::pin(async move { flag.store(true, Ordering::SeqCst) })),
            })
        });
        let _stream = spawn(
            rt.handle().clone(),
            connect,
            sink.clone(),
            Phases::default().report(),
        )
        .unwrap();
        wait_until("closed", || closed.load(Ordering::SeqCst));
        assert_eq!(sink.log(), vec!["end Stopped"]);
    }

    #[test]
    fn a_panicking_sink_ends_the_stream_as_an_error() {
        struct Panicky;
        impl VideoSink for Panicky {
            fn on_format(&self, _: VideoFormat) {
                panic!("shell bug");
            }
            fn on_access_unit(&self, _: AccessUnit) {}
            fn on_end(&self, _: StreamEnd) {}
        }
        let rt = runtime();
        let phases = Phases::default();
        let _stream = spawn(
            rt.handle().clone(),
            connected(Script::endless()),
            Arc::new(Panicky),
            phases.report(),
        )
        .unwrap();
        wait_until("phase", || !phases.seen().is_empty());
        assert_eq!(phases.seen(), vec![Phase::Ended(StreamEnd::Error)]);
    }

    #[test]
    fn live_ends_map_onto_stream_ends() {
        assert_eq!(end_reason(&LiveEnd::Ended), StreamEnd::Stopped);
        assert_eq!(end_reason(&LiveEnd::Status(401)), StreamEnd::AuthFailed);
        assert_eq!(end_reason(&LiveEnd::Status(403)), StreamEnd::AuthFailed);
        assert_eq!(end_reason(&LiveEnd::Status(404)), StreamEnd::Offline);
        assert_eq!(end_reason(&LiveEnd::Status(503)), StreamEnd::Offline);
        assert_eq!(end_reason(&LiveEnd::Unsupported), StreamEnd::Unsupported);
        assert_eq!(end_reason(&LiveEnd::Error("x".into())), StreamEnd::Error);
    }

    #[test]
    fn formats_map_both_codecs() {
        let f = |codec| {
            format_of(MediaFormat {
                codec,
                width: 4,
                height: 3,
                parameter_sets: vec![vec![1]],
            })
        };
        assert_eq!(f(Codec::H264).codec, VideoCodec::H264);
        assert_eq!(f(Codec::H265).codec, VideoCodec::H265);
        assert_eq!(f(Codec::H265).parameter_sets, vec![vec![1u8]]);
    }

    /// Answers the first request on a loopback port with `status`, then closes.
    async fn refuse_with(status: &str) -> Url {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = Url::parse(&format!("rtsp://{}/live", listener.local_addr().unwrap())).unwrap();
        let reply = format!("RTSP/1.0 {status}\r\nCSeq: 1\r\n\r\n");
        tokio::spawn(async move {
            let (mut s, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 1024];
            let _ = s.read(&mut buf).await;
            s.write_all(reply.as_bytes()).await.unwrap();
        });
        url
    }

    fn rtsp_session(url: &Url) -> StreamSession {
        use camdeck_core::ids::SessionId;
        use camdeck_core::source::{QuirkSet, RtspUrl, SourceDescriptor};
        StreamSession {
            id: SessionId::new("s1"),
            source: SourceDescriptor::Rtsp {
                url: RtspUrl::parse(url.as_str()).unwrap(),
                auth: None,
                codec_hint: None,
                quirks: QuirkSet::default(),
                expires_at: None,
            },
        }
    }

    #[tokio::test]
    async fn rtsp_refusals_map_to_stream_ends() {
        let secrets = camdeck_core::secret::InMemorySecretStore::new();
        for (status, want) in [
            ("404 Not Found", StreamEnd::Offline),
            ("401 Unauthorized", StreamEnd::AuthFailed),
            ("403 Forbidden", StreamEnd::AuthFailed),
        ] {
            let url = refuse_with(status).await;
            let got = open_source(&rtsp_session(&url), &secrets).await.err();
            assert_eq!(got, Some(want), "{status}");
        }
    }

    #[tokio::test]
    async fn an_unreachable_rtsp_server_is_an_error() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = Url::parse(&format!("rtsp://{}/live", listener.local_addr().unwrap())).unwrap();
        drop(listener);
        let secrets = camdeck_core::secret::InMemorySecretStore::new();
        let got = open_source(&rtsp_session(&url), &secrets).await.err();
        assert_eq!(got, Some(StreamEnd::Error));
    }

    #[tokio::test]
    async fn pipe_and_missing_secret_sources_fail_cleanly() {
        use camdeck_core::ids::{CredentialRef, SessionId};
        use camdeck_core::secret::RtspAuth;
        use camdeck_core::source::SourceDescriptor;
        let secrets = camdeck_core::secret::InMemorySecretStore::new();
        let pipe = StreamSession {
            id: SessionId::new("p"),
            source: SourceDescriptor::Pipe {
                name: r"\\.\pipe\x".into(),
            },
        };
        assert_eq!(
            open_source(&pipe, &secrets).await.err(),
            Some(StreamEnd::Unsupported)
        );

        let with_ref = |url: &Url, r: CredentialRef| {
            let mut session = rtsp_session(url);
            if let SourceDescriptor::Rtsp { auth, .. } = &mut session.source {
                *auth = Some(RtspAuth {
                    username: Some("admin".into()),
                    secret: camdeck_core::secret::AuthSecret::Ref(r),
                });
            }
            session
        };
        // A bridge secret the vault no longer has is a credential problem.
        let url = Url::parse("rtsp://127.0.0.1:9/live").unwrap();
        assert_eq!(
            open_source(
                &with_ref(&url, CredentialRef::bridge("b", "acc", "pass")),
                &secrets
            )
            .await
            .err(),
            Some(StreamEnd::AuthFailed)
        );
        // A LAN camera may have no password (ADR-0007): the stream connects without
        // credentials, so the server's own answer decides.
        let url = refuse_with("404 Not Found").await;
        assert_eq!(
            open_source(&with_ref(&url, CredentialRef::lan("none")), &secrets)
                .await
                .err(),
            Some(StreamEnd::Offline)
        );
    }
}
