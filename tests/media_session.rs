//! Owner: T17. Integration tests: media_session.
//!
//! The tile runner against a local MediaMTX, with a `FakeOpener` standing in for a provider.
//! Real time (MediaMTX runs in real time, so `start_paused` does not apply). They run on the
//! CPU path under `CAMDECK_DECODE=cpu`. Credentials are fake.
#![forbid(unsafe_code)]

mod support;

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use camdeck_core::caps::{DecodeMode, StreamId};
use camdeck_core::error::Error;
use camdeck_core::frame::{FrameSlot, RepaintFn, TileSize};
use camdeck_core::ids::{CredentialRef, SessionId};
use camdeck_core::secret::{AuthSecret, InMemorySecretStore, RtspAuth, SecretStore};
use camdeck_core::source::{QuirkSet, RtspUrl, SourceDescriptor};
use camdeck_core::traits::{
    BoxFuture, Image, ProviderEvent, ProviderHealth, Snapshot, SourceOpener, StreamSession,
};
use camdeck_media::d3d::D3d11Factory;
use camdeck_media::device_manager::DeviceManager;
use camdeck_media::path::{TileView, env_forces_cpu};
use camdeck_media::runner::{TileHandle, TileRunner};
use camdeck_media::session::{Hint, SessionTuning, StateKind};
use secrecy::SecretString;
use tokio::sync::{broadcast, watch};

use support::mediamtx::{Fixture, MediaMtx};
use support::temp_home;

const TILE: TileSize = TileSize { w: 640, h: 360 };

/// A provider stand-in: hands out the MediaMTX URL under fresh session ids and counts calls.
struct FakeOpener {
    url: String,
    auth: Option<RtspAuth>,
    /// `expires_at` = open time + this.
    ttl: Option<Duration>,
    fail: AtomicBool,
    opens: AtomicUsize,
    closes: AtomicUsize,
    last: Mutex<Option<SessionId>>,
    prefix: &'static str,
}

impl FakeOpener {
    fn new(url: String, prefix: &'static str) -> Self {
        Self {
            url,
            auth: None,
            ttl: None,
            fail: AtomicBool::new(false),
            opens: AtomicUsize::new(0),
            closes: AtomicUsize::new(0),
            last: Mutex::new(None),
            prefix,
        }
    }

    fn opens(&self) -> usize {
        self.opens.load(Ordering::SeqCst)
    }

    fn closes(&self) -> usize {
        self.closes.load(Ordering::SeqCst)
    }

    fn last(&self) -> Option<SessionId> {
        self.last.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }
}

impl SourceOpener for FakeOpener {
    fn open(&self) -> BoxFuture<'_, Result<StreamSession, Error>> {
        Box::pin(async move {
            if self.fail.load(Ordering::SeqCst) {
                return Err(Error::Offline { device: None });
            }
            let n = self.opens.fetch_add(1, Ordering::SeqCst) + 1;
            let id = SessionId::new(format!("{}{n}", self.prefix));
            *self.last.lock().unwrap_or_else(|p| p.into_inner()) = Some(id.clone());
            Ok(StreamSession {
                id,
                source: SourceDescriptor::Rtsp {
                    url: RtspUrl::parse(&self.url).expect("rtsp url"),
                    auth: self.auth.clone(),
                    codec_hint: None,
                    quirks: QuirkSet::default(),
                    expires_at: self.ttl.map(|t| SystemTime::now() + t),
                },
            })
        })
    }

    fn close<'a>(&'a self, _session: &'a SessionId) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            self.closes.fetch_add(1, Ordering::SeqCst);
        })
    }
}

/// Every state the tile published, in order, with the time it was seen.
#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<(Instant, TileView)>>>);

impl Log {
    fn record(mut rx: watch::Receiver<TileView>) -> Self {
        let log = Log::default();
        let inner = log.0.clone();
        let first = rx.borrow_and_update().clone();
        inner
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .push((Instant::now(), first));
        tokio::spawn(async move {
            while rx.changed().await.is_ok() {
                let v = rx.borrow_and_update().clone();
                inner
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .push((Instant::now(), v));
            }
        });
        log
    }

    fn states(&self) -> Vec<StateKind> {
        let all = self.0.lock().unwrap_or_else(|p| p.into_inner());
        all.iter().map(|(_, v)| v.state).collect()
    }

    fn last(&self) -> TileView {
        let all = self.0.lock().unwrap_or_else(|p| p.into_inner());
        all.last()
            .map(|(_, v)| v.clone())
            .expect("at least one view")
    }

    /// Waits until a view published at index >= `from` is in `kind`; returns its index.
    async fn wait(&self, from: usize, kind: StateKind, within: Duration) -> usize {
        let deadline = Instant::now() + within;
        loop {
            {
                let all = self.0.lock().unwrap_or_else(|p| p.into_inner());
                if let Some(i) = all.iter().skip(from).position(|(_, v)| v.state == kind) {
                    return from + i;
                }
            }
            assert!(
                Instant::now() < deadline,
                "no {kind:?} within {within:?}; states so far: {:?}",
                self.states()
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

/// Takes frames out of the slot and keeps the longest gap between two of them.
struct GapMeter {
    max_gap_ms: Arc<AtomicUsize>,
    frames: Arc<AtomicUsize>,
    task: tokio::task::JoinHandle<()>,
}

impl GapMeter {
    fn start(slot: Arc<FrameSlot>) -> Self {
        let max_gap_ms = Arc::new(AtomicUsize::new(0));
        let frames = Arc::new(AtomicUsize::new(0));
        let (gap, count) = (max_gap_ms.clone(), frames.clone());
        let task = tokio::spawn(async move {
            let mut last: Option<Instant> = None;
            loop {
                if slot.take().is_some() {
                    let now = Instant::now();
                    if let Some(prev) = last {
                        let ms = usize::try_from(now.duration_since(prev).as_millis())
                            .unwrap_or(usize::MAX);
                        gap.fetch_max(ms, Ordering::SeqCst);
                    }
                    last = Some(now);
                    count.fetch_add(1, Ordering::SeqCst);
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        });
        Self {
            max_gap_ms,
            frames,
            task,
        }
    }

    fn reset(&self) {
        self.max_gap_ms.store(0, Ordering::SeqCst);
    }

    fn max_gap(&self) -> Duration {
        Duration::from_millis(self.max_gap_ms.load(Ordering::SeqCst) as u64)
    }

    fn frames(&self) -> usize {
        self.frames.load(Ordering::SeqCst)
    }
}

impl Drop for GapMeter {
    fn drop(&mut self) {
        self.task.abort();
    }
}

struct Tile {
    handle: TileHandle,
    log: Log,
    slot: Arc<FrameSlot>,
    health: watch::Sender<ProviderHealth>,
    events: broadcast::Sender<ProviderEvent>,
}

struct Opts {
    store: Arc<InMemorySecretStore>,
    health: ProviderHealth,
    device_snapshot: Option<Arc<dyn Snapshot>>,
    tuning: SessionTuning,
}

impl Default for Opts {
    fn default() -> Self {
        Self {
            store: Arc::new(InMemorySecretStore::new()),
            health: ProviderHealth::Running,
            device_snapshot: None,
            tuning: SessionTuning::default(),
        }
    }
}

fn spawn(opener: Arc<FakeOpener>, opts: Opts) -> Tile {
    let env_cpu = env_forces_cpu();
    // The device manager is never built when the CPU path is forced.
    let gpu = (!env_cpu).then(|| DeviceManager::new(Arc::new(D3d11Factory::new())));
    let (health, health_rx) = watch::channel(opts.health);
    let (events, events_rx) = broadcast::channel(16);
    let slot = Arc::new(FrameSlot::default());
    let repaint: RepaintFn = Arc::new(|| {});
    let store: Arc<dyn SecretStore> = opts.store;
    let handle = TileRunner::spawn_with_tuning(
        opener,
        store,
        health_rx,
        gpu,
        DecodeMode::Auto,
        env_cpu,
        events_rx,
        opts.device_snapshot,
        slot.clone(),
        repaint,
        opts.tuning,
    );
    handle.set_target(TILE);
    let log = Log::record(handle.state());
    Tile {
        handle,
        log,
        slot,
        health,
        events,
    }
}

async fn wait_until(what: &str, within: Duration, mut cond: impl FnMut() -> bool) {
    let deadline = Instant::now() + within;
    while !cond() {
        assert!(Instant::now() < deadline, "{what} not within {within:?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn reconnects_after_publisher_restart() {
    let Some(mut mtx) = MediaMtx::start(&[("cam", Fixture::H264_720p)], None) else {
        return;
    };
    let opener = Arc::new(FakeOpener::new(mtx.url("cam"), "s"));
    let tile = spawn(opener.clone(), Opts::default());
    let live = tile
        .log
        .wait(0, StateKind::Live, Duration::from_secs(10))
        .await;

    mtx.kill_publisher("cam");
    let rc = tile
        .log
        .wait(live, StateKind::Reconnecting, Duration::from_secs(15))
        .await;
    mtx.restart_publisher("cam");
    tile.log
        .wait(rc, StateKind::Live, Duration::from_secs(15))
        .await;
    assert!(opener.opens() >= 2, "the runner reopened the session");
    assert!(opener.closes() >= 1, "the dead session was closed");
    tile.handle.close();
}

#[tokio::test]
async fn expires_at_refresh_is_make_before_break() {
    let Some(mtx) = MediaMtx::start(&[("cam", Fixture::H264_720p)], None) else {
        return;
    };
    // expires_at = now + 35 s: ExpiresSoon fires 30 s early, about 5 s after the open.
    let mut fake = FakeOpener::new(mtx.url("cam"), "s");
    fake.ttl = Some(Duration::from_secs(35));
    let opener = Arc::new(fake);
    let tile = spawn(opener.clone(), Opts::default());
    let meter = GapMeter::start(tile.slot.clone());
    let live = tile
        .log
        .wait(0, StateKind::Live, Duration::from_secs(10))
        .await;
    wait_until("first frame in the slot", Duration::from_secs(5), || {
        meter.frames() > 0
    })
    .await;
    meter.reset();

    let refreshing = tile
        .log
        .wait(live, StateKind::Refreshing, Duration::from_secs(10))
        .await;
    tile.log
        .wait(refreshing, StateKind::Live, Duration::from_secs(10))
        .await;
    assert_eq!(opener.opens(), 2, "one open plus one refresh");
    wait_until("old session closed", Duration::from_secs(2), || {
        opener.closes() >= 1
    })
    .await;
    // Frames keep coming from the new session after the old one is closed.
    let before = meter.frames();
    wait_until("frames after the refresh", Duration::from_secs(2), || {
        meter.frames() > before + 5
    })
    .await;
    assert!(
        meter.max_gap() <= Duration::from_secs(1),
        "frame gap {:?} during the refresh",
        meter.max_gap()
    );
    tile.handle.close();
}

#[tokio::test]
async fn main_to_sub_switch_keeps_frames_flowing() {
    let Some(mtx) = MediaMtx::start(
        &[("main", Fixture::H264_720p), ("sub", Fixture::H264_720p)],
        None,
    ) else {
        return;
    };
    let main = Arc::new(FakeOpener::new(mtx.url("main"), "m"));
    let sub = Arc::new(FakeOpener::new(mtx.url("sub"), "u"));
    let tile = spawn(main.clone(), Opts::default());
    let meter = GapMeter::start(tile.slot.clone());
    tile.log
        .wait(0, StateKind::Live, Duration::from_secs(10))
        .await;
    wait_until("first frame in the slot", Duration::from_secs(5), || {
        meter.frames() > 0
    })
    .await;
    meter.reset();
    assert_eq!(tile.log.last().stream, StreamId::Main);

    tile.handle.switch_stream_to(sub.clone(), StreamId::Sub);
    wait_until("sub stream on screen", Duration::from_secs(10), || {
        tile.log.last().stream == StreamId::Sub
    })
    .await;
    wait_until("main session closed", Duration::from_secs(2), || {
        main.closes() >= 1
    })
    .await;
    let before = meter.frames();
    wait_until("frames from the sub stream", Duration::from_secs(2), || {
        meter.frames() > before + 5
    })
    .await;
    assert_eq!(sub.opens(), 1);
    assert_eq!(main.opens(), 1);
    assert_eq!(tile.log.last().state, StateKind::Live);
    assert!(
        meter.max_gap() <= Duration::from_secs(1),
        "frame gap {:?} during the switch",
        meter.max_gap()
    );
    tile.handle.close();
}

#[tokio::test]
async fn secret_store_unavailable_state() {
    let Some(mtx) = MediaMtx::start(&[("cam", Fixture::H264_720p)], None) else {
        return;
    };
    let store = Arc::new(InMemorySecretStore::new());
    store.set_unavailable(true);
    let mut fake = FakeOpener::new(mtx.url("cam"), "s");
    fake.auth = Some(RtspAuth {
        username: Some("viewer".into()),
        secret: AuthSecret::Ref(CredentialRef::lan("fake-cam")),
    });
    let opener = Arc::new(fake);
    let tile = spawn(
        opener.clone(),
        Opts {
            store,
            ..Opts::default()
        },
    );
    let i = tile
        .log
        .wait(
            0,
            StateKind::SecretStoreUnavailable,
            Duration::from_secs(10),
        )
        .await;
    let view = tile.log.0.lock().expect("log")[i].1.clone();
    assert_eq!(view.hint, Some(Hint::SecretStoreUnavailable));
    // The session it could not use was handed back.
    wait_until("session closed", Duration::from_secs(2), || {
        opener.closes() >= 1
    })
    .await;
    tile.handle.close();
}

/// A tile whose source points at a LAN credential ref, with `store` behind it.
fn lan_tile(mtx: &MediaMtx, store: Arc<InMemorySecretStore>) -> Tile {
    let mut fake = FakeOpener::new(mtx.url("cam"), "s");
    fake.auth = Some(RtspAuth {
        username: Some("fake-user".into()),
        secret: AuthSecret::Ref(CredentialRef::lan("fake-cam")),
    });
    spawn(
        Arc::new(fake),
        Opts {
            store,
            ..Opts::default()
        },
    )
}

#[tokio::test]
async fn lan_without_secret_opens_authless_camera() {
    let Some(mtx) = MediaMtx::start(&[("cam", Fixture::H264_720p)], None) else {
        return;
    };
    let tile = lan_tile(&mtx, Arc::new(InMemorySecretStore::new()));
    tile.log
        .wait(0, StateKind::Live, Duration::from_secs(10))
        .await;
    assert!(
        !tile.log.states().contains(&StateKind::AuthFailed),
        "no stored secret is not an auth failure"
    );
    tile.handle.close();
}

#[tokio::test]
async fn lan_without_secret_on_auth_camera_asks_for_password() {
    let Some(mtx) = MediaMtx::start(
        &[("cam", Fixture::H264_720p)],
        Some(("fake-user", "FAKE-PASS")),
    ) else {
        return;
    };
    let tile = lan_tile(&mtx, Arc::new(InMemorySecretStore::new()));
    let i = tile
        .log
        .wait(0, StateKind::AuthFailed, Duration::from_secs(10))
        .await;
    let view = tile.log.0.lock().expect("log")[i].1.clone();
    assert_eq!(view.hint, Some(Hint::EnterPassword));
    tile.handle.close();
}

#[tokio::test]
async fn lan_with_secret_authenticates_as_before() {
    let Some(mtx) = MediaMtx::start(
        &[("cam", Fixture::H264_720p)],
        Some(("fake-user", "FAKE-PASS")),
    ) else {
        return;
    };
    let store = Arc::new(InMemorySecretStore::new());
    store
        .set(
            &CredentialRef::lan("fake-cam"),
            &SecretString::from("FAKE-PASS".to_owned()),
        )
        .expect("set");
    let tile = lan_tile(&mtx, store);
    tile.log
        .wait(0, StateKind::Live, Duration::from_secs(10))
        .await;
    tile.handle.close();
}

#[tokio::test]
async fn provider_down_then_up() {
    let Some(mtx) = MediaMtx::start(&[("cam", Fixture::H264_720p)], None) else {
        return;
    };
    let fake = FakeOpener::new(mtx.url("cam"), "s");
    fake.fail.store(true, Ordering::SeqCst);
    let opener = Arc::new(fake);
    let tile = spawn(
        opener.clone(),
        Opts {
            health: ProviderHealth::Unavailable {
                reason: "fake outage".into(),
            },
            ..Opts::default()
        },
    );
    let down = tile
        .log
        .wait(0, StateKind::ProviderUnavailable, Duration::from_secs(10))
        .await;
    assert_eq!(tile.log.last().hint, Some(Hint::ProviderUnavailable));

    opener.fail.store(false, Ordering::SeqCst);
    tile.health
        .send(ProviderHealth::Running)
        .expect("runner alive");
    tile.log
        .wait(down, StateKind::Live, Duration::from_secs(10))
        .await;
    assert_eq!(tile.log.last().hint, None);
    tile.handle.close();
}

#[tokio::test]
async fn hidden_pauses_after_10s() {
    let Some(mtx) = MediaMtx::start(&[("cam", Fixture::H264_720p)], None) else {
        return;
    };
    let hidden_pause = Duration::from_millis(100);
    let opener = Arc::new(FakeOpener::new(mtx.url("cam"), "s"));
    let tile = spawn(
        opener.clone(),
        Opts {
            tuning: SessionTuning {
                hidden_pause,
                ..SessionTuning::default()
            },
            ..Opts::default()
        },
    );
    let live = tile
        .log
        .wait(0, StateKind::Live, Duration::from_secs(10))
        .await;

    let hidden_at = Instant::now();
    tile.handle.set_visible(false);
    // Hidden frames are still decoded, so a hidden tile does not stall into Reconnecting.
    tokio::time::sleep(hidden_pause - Duration::from_millis(10)).await;
    assert_eq!(
        tile.log.last().state,
        StateKind::Live,
        "not paused before hidden_pause"
    );
    assert_eq!(opener.closes(), 0);
    let paused = tile
        .log
        .wait(live, StateKind::Paused, Duration::from_secs(3))
        .await;
    assert!(hidden_at.elapsed() >= hidden_pause);
    wait_until("session closed", Duration::from_secs(2), || {
        opener.closes() == 1
    })
    .await;

    tile.handle.set_visible(true);
    tile.log
        .wait(paused, StateKind::Live, Duration::from_secs(10))
        .await;
    assert_eq!(opener.opens(), 2);
    tile.handle.close();
}

#[tokio::test]
async fn stream_ended_event_reconnects() {
    let Some(mtx) = MediaMtx::start(&[("cam", Fixture::H264_720p)], None) else {
        return;
    };
    let opener = Arc::new(FakeOpener::new(mtx.url("cam"), "s"));
    let tile = spawn(opener.clone(), Opts::default());
    let live = tile
        .log
        .wait(0, StateKind::Live, Duration::from_secs(10))
        .await;

    // Another session's end is not this tile's business.
    tile.events
        .send(ProviderEvent::StreamEnded(SessionId::new("other")))
        .expect("runner subscribed");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(
        !tile.log.states()[live..].contains(&StateKind::Reconnecting),
        "a foreign session's end changed nothing"
    );

    let id = opener.last().expect("a session is open");
    tile.events
        .send(ProviderEvent::StreamEnded(id))
        .expect("runner subscribed");
    let rc = tile
        .log
        .wait(live, StateKind::Reconnecting, Duration::from_secs(2))
        .await;
    tile.log
        .wait(rc, StateKind::Live, Duration::from_secs(15))
        .await;
    assert_eq!(opener.opens(), 2);
    tile.handle.close();
}

/// A device snapshot that always fails, with a fake secret in its vendor text.
struct FailingSnapshot(AtomicUsize);

impl Snapshot for FailingSnapshot {
    fn snapshot(&self, _: Option<u32>) -> BoxFuture<'_, Result<Image, Error>> {
        Box::pin(async move {
            self.0.fetch_add(1, Ordering::SeqCst);
            Err(Error::Vendor {
                code: "500".into(),
                message: "SENTINEL-7f3a9c-DO-NOT-LEAK".into(),
            })
        })
    }
}

fn is_jpeg(path: &Path) -> bool {
    let bytes = std::fs::read(path).expect("read snapshot");
    bytes.len() > 4 && bytes.starts_with(&[0xFF, 0xD8]) && bytes.ends_with(&[0xFF, 0xD9])
}

#[tokio::test]
async fn device_snapshot_failure_falls_back_once() {
    let Some(mtx) = MediaMtx::start(&[("cam", Fixture::H264_720p)], None) else {
        return;
    };
    let device = Arc::new(FailingSnapshot(AtomicUsize::new(0)));
    let opener = Arc::new(FakeOpener::new(mtx.url("cam"), "s"));
    let tile = spawn(
        opener,
        Opts {
            device_snapshot: Some(device.clone()),
            ..Opts::default()
        },
    );
    tile.log
        .wait(0, StateKind::Live, Duration::from_secs(10))
        .await;
    let dir = temp_home();
    let first = tile
        .handle
        .snapshot("Cổng trước", dir.path())
        .await
        .expect("snapshot from the decoded frame");
    assert_eq!(device.0.load(Ordering::SeqCst), 1, "device tried once");
    assert!(first.starts_with(dir.path()));
    let name = first.file_name().and_then(|n| n.to_str()).expect("name");
    assert!(
        name.starts_with("Cổng trước_") && name.ends_with(".jpg"),
        "{name}"
    );
    assert!(is_jpeg(&first), "fallback wrote a JPEG");

    // A second snapshot in the same second never overwrites the first.
    let second = tile
        .handle
        .snapshot("Cổng trước", dir.path())
        .await
        .expect("second snapshot");
    assert_ne!(first, second);
    assert!(is_jpeg(&first) && is_jpeg(&second));
    // The one-WARN, secret-free log line is pinned by the inline test in `snapshot.rs`
    // (this crate has no tracing subscriber to capture it).
    tile.handle.close();
}
