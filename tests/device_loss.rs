//! Owner: T17. Integration tests: device_loss.
//!
//! GPU device loss while a tile decodes on the hardware path: the tile shows `DeviceLost`
//! and is live again within 5 s of it, and no D3D11 objects leak. Needs the `fault-injection`
//! feature of this crate (`--features fault-injection`), a hardware D3D11 adapter and
//! MediaMTX; otherwise it prints `SKIPPED` and passes. The leak check also needs the D3D11
//! debug layer (Windows optional feature "Graphics Tools") and is skipped without it.
//!
//! The decoder reports each hardware frame through `d3d::fault_tick()`; the factory from
//! `D3d11Factory::with_fault_after` makes the first device fail after that many frames.
#![forbid(unsafe_code)]

#[cfg(not(feature = "fault-injection"))]
#[test]
fn device_lost_recovers_live_within_5s() {
    println!("SKIPPED: build camdeck-tests with --features fault-injection");
}

#[cfg(feature = "fault-injection")]
mod support;

#[cfg(feature = "fault-injection")]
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
    use camdeck_media::d3d::{D3d11Device, D3d11Factory, fault_frames, live_object_count};
    use camdeck_media::device_manager::DeviceManager;
    use camdeck_media::path::{DecodePath, TileView};
    use camdeck_media::runner::TileRunner;
    use camdeck_media::session::StateKind;
    use tokio::sync::{broadcast, watch};

    use crate::support::mediamtx::{Fixture, MediaMtx};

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
        let objects_before = live_object_count();
        let gpu = DeviceManager::new(Arc::new(D3d11Factory::with_fault_after(FRAMES)));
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

        // The decoder counts hardware frames; the first device fails after FRAMES of them.
        println!("hw frames so far: {}", fault_frames());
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
        assert!(fault_frames() >= FRAMES, "the decoder reported its frames");

        handle.close();
        drop(handle);
        // The runner drops the state sender (and its pipeline and device) when it ends.
        let ended = tokio::time::timeout(Duration::from_secs(5), async {
            while rx.changed().await.is_ok() {}
        })
        .await;
        assert!(ended.is_ok(), "tile runner did not stop after close");

        let Some(before) = objects_before else {
            println!("SKIPPED leak check: D3D11 debug layer not installed");
            return;
        };
        // FFmpeg and the recovery task release their references shortly after the runner.
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut after = live_object_count();
        while after != Some(before) && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(100)).await;
            after = live_object_count();
        }
        assert_eq!(after, Some(before), "live D3D11 objects before vs after");
    }
}
