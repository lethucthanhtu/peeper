//! Owner: T17. Integration tests: device_loss.
//!
//! GPU device loss while a tile decodes on the hardware path: the tile shows `DeviceLost`
//! and is live again within 5 s of it. Needs `camdeck-media/fault-injection`, a hardware
//! D3D11 adapter and MediaMTX; otherwise it prints `SKIPPED` and passes.
//!
//! `CAMDECK_FAULT` is read by `D3d11Factory::new`, and this crate forbids `unsafe` (so no
//! `set_var`): the test re-runs its own binary with the variable set and checks the child.
#![forbid(unsafe_code)]

mod support;

mod fault {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    use camdeck_core::caps::DecodeMode;
    use camdeck_core::error::Error;
    use camdeck_core::frame::{FrameSlot, RepaintFn, TileSize};
    use camdeck_core::ids::SessionId;
    use camdeck_core::secret::{InMemorySecretStore, SecretStore};
    use camdeck_core::source::{QuirkSet, RtspUrl, SourceDescriptor};
    use camdeck_core::traits::{BoxFuture, ProviderHealth, SourceOpener, StreamSession};
    use camdeck_media::d3d::{D3d11Device, D3d11Factory, fault_frames, fault_tick};
    use camdeck_media::device_manager::DeviceManager;
    use camdeck_media::path::{DecodePath, TileView};
    use camdeck_media::runner::TileRunner;
    use camdeck_media::session::StateKind;
    use tokio::sync::{broadcast, watch};

    use crate::support::mediamtx::{Fixture, MediaMtx};

    const TEST: &str = "fault::device_lost_recovers_live_within_5s";
    const FAULT: &str = "device_lost_after=50";
    const FRAMES: u64 = 50;

    /// Hands out the MediaMTX URL under fresh session ids.
    struct FakeOpener {
        url: String,
        opens: AtomicUsize,
    }

    impl SourceOpener for FakeOpener {
        fn open(&self) -> BoxFuture<'_, Result<StreamSession, Error>> {
            Box::pin(async move {
                let n = self.opens.fetch_add(1, Ordering::SeqCst) + 1;
                Ok(StreamSession {
                    id: SessionId::new(format!("s{n}")),
                    source: SourceDescriptor::Rtsp {
                        url: RtspUrl::parse(&self.url).expect("rtsp url"),
                        auth: None,
                        codec_hint: None,
                        quirks: QuirkSet::default(),
                        expires_at: None,
                    },
                })
            })
        }

        fn close<'a>(&'a self, _session: &'a SessionId) -> BoxFuture<'a, ()> {
            Box::pin(async {})
        }
    }

    /// Waits until `rx` shows `kind`; returns that view and when it was seen.
    async fn wait_for(
        rx: &mut watch::Receiver<TileView>,
        kind: StateKind,
        within: Duration,
        seen: &mut Vec<StateKind>,
    ) -> (TileView, Instant) {
        let deadline = tokio::time::Instant::now() + within;
        loop {
            let v = rx.borrow_and_update().clone();
            if seen.last() != Some(&v.state) {
                seen.push(v.state);
            }
            if v.state == kind {
                return (v, Instant::now());
            }
            match tokio::time::timeout_at(deadline, rx.changed()).await {
                Ok(Ok(())) => {}
                Ok(Err(_)) => panic!("tile runner stopped; states: {seen:?}"),
                Err(_) => panic!("no {kind:?} within {within:?}; states: {seen:?}"),
            }
        }
    }

    #[test]
    fn device_lost_recovers_live_within_5s() {
        if std::env::var_os("CAMDECK_FAULT").is_some() {
            child();
            return;
        }
        let exe = std::env::current_exe().expect("test binary path");
        let out = std::process::Command::new(exe)
            .args([TEST, "--exact", "--nocapture", "--test-threads=1"])
            .env("CAMDECK_FAULT", FAULT)
            .env_remove("CAMDECK_DECODE")
            .output()
            .expect("run the fault-injection child");
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        println!("{stdout}");
        eprintln!("{stderr}");
        assert!(out.status.success(), "child failed: {}", out.status);
        assert!(
            stdout.contains("1 passed"),
            "the child did not run the test"
        );
    }

    fn child() {
        match D3d11Device::create() {
            Ok(d) if !d.adapter().is_software() => {}
            Ok(_) => {
                println!("SKIPPED: software D3D11 adapter only");
                return;
            }
            Err(_) => {
                println!("SKIPPED: no D3D11 device");
                return;
            }
        }
        let Some(mtx) = MediaMtx::start(&[("cam", Fixture::H264_720p)], None) else {
            println!("SKIPPED: MediaMTX or fixtures not available");
            return;
        };
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("runtime");
        rt.block_on(run(&mtx));
        drop(mtx);
    }

    async fn run(mtx: &MediaMtx) {
        let gpu = DeviceManager::new(Arc::new(D3d11Factory::new()));
        let opener = Arc::new(FakeOpener {
            url: mtx.url("cam"),
            opens: AtomicUsize::new(0),
        });
        let (_health, health_rx) = watch::channel(ProviderHealth::Running);
        let (_events, events_rx) = broadcast::channel(16);
        let store: Arc<dyn SecretStore> = Arc::new(InMemorySecretStore::new());
        let slot = Arc::new(FrameSlot::default());
        let repaint: RepaintFn = Arc::new(|| {});
        let handle = TileRunner::spawn(
            opener.clone(),
            store,
            health_rx,
            Some(gpu),
            DecodeMode::Auto,
            false,
            events_rx,
            None,
            slot.clone(),
            repaint,
        );
        handle.set_target(TileSize { w: 640, h: 360 });
        let mut rx = handle.state();
        let mut seen = Vec::new();

        let (live, _) =
            wait_for(&mut rx, StateKind::Live, Duration::from_secs(10), &mut seen).await;
        if live.path != Some(DecodePath::Hw) {
            println!("SKIPPED: the stream opened on {:?}, not Hw", live.path);
            handle.close();
            return;
        }

        // The decoder does not count frames itself; report the threshold here.
        fault_tick();
        if fault_frames() == 0 {
            println!("SKIPPED: camdeck-media was built without the fault-injection feature");
            handle.close();
            return;
        }
        while fault_frames() < FRAMES {
            fault_tick();
        }
        let (_, lost_at) = wait_for(
            &mut rx,
            StateKind::DeviceLost,
            Duration::from_secs(5),
            &mut seen,
        )
        .await;
        let (back, back_at) =
            wait_for(&mut rx, StateKind::Live, Duration::from_secs(5), &mut seen).await;
        let took = back_at.duration_since(lost_at);
        println!("recovered in {took:?} on {:?}; states: {seen:?}", back.path);
        assert!(took <= Duration::from_secs(5), "recovery took {took:?}");
        // A loss from `Live` resumes the decoder on the new device, same provider session.
        assert_eq!(back.path, Some(DecodePath::Hw), "recovered on the hw path");
        let _ = slot.take();
        let deadline = Instant::now() + Duration::from_secs(5);
        while slot.take().is_none() {
            assert!(Instant::now() < deadline, "no frame after recovery");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(opener.opens.load(Ordering::SeqCst), 1, "no provider reopen");
        handle.close();
    }
}
