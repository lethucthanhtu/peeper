//! Integration tests: media_rtsp.
//!
//! RTSP demux, decode and hand-off against a local MediaMTX that republishes the committed
//! fixtures. They run on the CPU path under `CAMDECK_DECODE=cpu` (set by `scripts/env.ps1`);
//! run again with `CAMDECK_DECODE=` to cover the hardware path. Credentials are fake.
#![forbid(unsafe_code)]

mod support;

use std::sync::Arc;
use std::time::Duration;

use camdeck_core::caps::{Codec, DecodeMode};
use camdeck_core::error::Error;
use camdeck_core::frame::{DecodedFrame, FrameSlot, RepaintFn, TileSize};
use camdeck_core::ids::CredentialRef;
use camdeck_core::secret::{AuthSecret, InMemorySecretStore, RtspAuth, SecretStore};
use camdeck_core::source::{QuirkSet, RtspUrl, SourceDescriptor};
use camdeck_media::d3d::D3d11Factory;
use camdeck_media::device_manager::DeviceManager;
use camdeck_media::ffmpeg_check::ffmpeg_available;
use camdeck_media::path::{DecodePath, env_forces_cpu};
use camdeck_media::pipeline::{Pipeline, PipelineEvent, PipelineHandle};
use camdeck_media::secret::resolve;
use secrecy::{ExposeSecret, SecretString};
use tokio::sync::mpsc;

use support::mediamtx::{Fixture, MediaMtx};
use support::temp_home;

const TILE: TileSize = TileSize { w: 960, h: 540 };

struct FirstFrame {
    path: DecodePath,
    codec: Codec,
    w: u32,
    h: u32,
}

struct Running {
    slot: Arc<FrameSlot>,
    ev: mpsc::Receiver<PipelineEvent>,
    handle: PipelineHandle,
}

fn start(url: &str, target: TileSize) -> Running {
    start_with(url, target, None)
}

fn start_with(url: &str, target: TileSize, creds: Option<(&str, &str)>) -> Running {
    assert!(!url.contains('@'), "the URL never carries userinfo");
    let (auth, secret) = match creds {
        Some((user, pass)) => {
            let secret = SecretString::from(pass.to_owned());
            let auth = RtspAuth {
                username: Some(user.to_owned()),
                secret: AuthSecret::Ephemeral(secret.clone()),
            };
            (Some(auth), Some(secret))
        }
        None => (None, None),
    };
    let desc = SourceDescriptor::Rtsp {
        url: RtspUrl::parse(url).expect("rtsp url"),
        auth,
        codec_hint: None,
        quirks: QuirkSet::default(),
        expires_at: None,
    };
    let env_cpu = env_forces_cpu();
    // The device manager is never built when the CPU path is forced.
    let gpu = (!env_cpu).then(|| DeviceManager::new(Arc::new(D3d11Factory::new())));
    let slot = Arc::new(FrameSlot::default());
    let (tx, ev) = mpsc::channel(64);
    let repaint: RepaintFn = Arc::new(|| {});
    let handle = Pipeline::start(
        desc,
        secret,
        slot.clone(),
        repaint,
        target,
        DecodeMode::Auto,
        env_cpu,
        gpu,
        tx,
    );
    Running { slot, ev, handle }
}

/// The first event that `pick` maps to `Some`, within `within`.
async fn wait_event<T>(
    ev: &mut mpsc::Receiver<PipelineEvent>,
    within: Duration,
    mut pick: impl FnMut(&PipelineEvent) -> Option<T>,
) -> Option<T> {
    let deadline = tokio::time::Instant::now() + within;
    loop {
        match tokio::time::timeout_at(deadline, ev.recv()).await {
            Ok(Some(e)) => {
                if let Some(t) = pick(&e) {
                    return Some(t);
                }
            }
            Ok(None) | Err(_) => return None,
        }
    }
}

fn is_first_frame(e: &PipelineEvent) -> Option<FirstFrame> {
    match e {
        PipelineEvent::FirstFrame {
            decoder,
            codec,
            w,
            h,
        } => Some(FirstFrame {
            path: decoder.path(),
            codec: *codec,
            w: *w,
            h: *h,
        }),
        PipelineEvent::Error(err) => panic!("pipeline error before the first frame: {err}"),
        PipelineEvent::RtspStatus(code) => panic!("RTSP status {code} before the first frame"),
        _ => None,
    }
}

async fn wait_frame(slot: &FrameSlot) -> DecodedFrame {
    let mut frame = None;
    support::wait_until(
        "frame in the slot",
        Duration::from_secs(5),
        Duration::from_millis(20),
        || {
            frame = slot.take();
            frame.is_some()
        },
    )
    .await;
    frame.expect("frame waited")
}

fn expected_path() -> DecodePath {
    if env_forces_cpu() {
        DecodePath::Cpu
    } else {
        DecodePath::Hw
    }
}

async fn first_frame_case(fixture: Fixture, w: u32, h: u32, codec: Codec) {
    let Some(mtx) = MediaMtx::start(&[("cam", fixture)], None) else {
        return;
    };
    let mut run = start(&mtx.url("cam"), TILE);
    let ff = wait_event(&mut run.ev, Duration::from_secs(5), is_first_frame)
        .await
        .expect("first frame within 5 s");
    assert_eq!((ff.w, ff.h, ff.codec), (w, h, codec));
    if env_forces_cpu() {
        assert_eq!(ff.path, DecodePath::Cpu);
    } else {
        println!(
            "decode path: {:?} (expected {:?})",
            ff.path,
            expected_path()
        );
    }
    let f = wait_frame(&run.slot).await;
    assert_eq!((f.width, f.height), (TILE.w, TILE.h));
    assert!(f.stride >= TILE.w * 4);
    assert!(f.data.len() >= (f.stride * f.height) as usize);
    assert!(run.handle.frames() > 0);
}

#[tokio::test]
async fn h264_first_frame_under_5s() {
    first_frame_case(Fixture::H264_720p, 1280, 720, Codec::H264).await;
}

#[tokio::test]
async fn hevc_first_frame_under_5s() {
    first_frame_case(Fixture::Hevc1440p, 2560, 1440, Codec::H265).await;
}

#[tokio::test]
async fn publisher_restart_ends_stream() {
    let Some(mut mtx) = MediaMtx::start(&[("cam", Fixture::H264_720p)], None) else {
        return;
    };
    let mut run = start(&mtx.url("cam"), TILE);
    wait_event(&mut run.ev, Duration::from_secs(5), is_first_frame)
        .await
        .expect("first frame");
    mtx.kill_publisher("cam");
    let end = wait_event(&mut run.ev, Duration::from_secs(12), |e| match e {
        PipelineEvent::Ended | PipelineEvent::Error(_) => Some(()),
        _ => None,
    })
    .await;
    assert!(
        end.is_some(),
        "no Ended/Error within 12 s of the publisher going away"
    );
}

#[cfg(feature = "fault-injection")]
#[tokio::test]
async fn skip_to_idr_under_slow_decoder() {
    let Some(mtx) = MediaMtx::start(&[("cam", Fixture::H264_720p)], None) else {
        return;
    };
    let mut run = start(&mtx.url("cam"), TILE);
    wait_event(&mut run.ev, Duration::from_secs(5), is_first_frame)
        .await
        .expect("first frame");
    run.handle.debug_slow_decoder(Duration::from_millis(200));
    tokio::time::sleep(Duration::from_secs(3)).await;
    let f1 = run.handle.frames();
    tokio::time::sleep(Duration::from_secs(2)).await;
    let f2 = run.handle.frames();
    let stats = run.handle.stats();
    assert!(stats.skips > 0, "no skip-to-IDR after 5 s: {stats:?}");
    assert!(stats.dropped_aus > 0, "{stats:?}");
    assert!(f2 > f1, "frames stopped arriving ({f1} -> {f2})");
    while let Ok(e) = run.ev.try_recv() {
        assert!(
            !matches!(
                e,
                PipelineEvent::Error(camdeck_core::error::MediaError::InvalidData)
            ),
            "skip-to-IDR must not feed the decoder broken data"
        );
    }
}

#[tokio::test]
async fn rtsp_401_reported() {
    let Some(mtx) = MediaMtx::start(
        &[("cam", Fixture::H264_720p)],
        Some(("fake-user", "FAKE-PASS")),
    ) else {
        return;
    };
    let mut run = start_with(
        &mtx.url("cam"),
        TILE,
        Some(("fake-user", "WRONG-FAKE-PASS")),
    );
    let status = wait_event(&mut run.ev, Duration::from_secs(5), |e| match e {
        PipelineEvent::RtspStatus(code) => Some(*code),
        PipelineEvent::FirstFrame { .. } => panic!("opened with a wrong password"),
        _ => None,
    })
    .await;
    assert_eq!(status, Some(401));
}

#[tokio::test]
async fn rtsp_auth_with_reserved_chars() {
    // The plan's "p@ss:w/rd%#1" minus the `:`: MediaMTX (gortsplib) splits Basic
    // credentials on every `:` and rejects `:`/`/`/`%` in plaintext (Digest) users, so no
    // MediaMTX setup can serve it. The URL-reserved `@ / % #` still go through.
    let pass = "p@ssw/rd%#1";
    let Some(mtx) = MediaMtx::start(&[("cam", Fixture::H264_720p)], Some(("admin", pass))) else {
        return;
    };
    let url = mtx.url("cam");
    assert!(!url.contains('@'));
    let mut run = start_with(&url, TILE, Some(("admin", pass)));
    wait_event(&mut run.ev, Duration::from_secs(5), is_first_frame)
        .await
        .expect("first frame within 5 s with reserved characters in the password");
}

/// Width and height from the first SOF0 marker of a JPEG.
fn jpeg_size(jpeg: &[u8]) -> Option<(u32, u32)> {
    let i = jpeg.windows(2).position(|w| w == [0xFF, 0xC0])?;
    let h = u32::from(u16::from_be_bytes([*jpeg.get(i + 5)?, *jpeg.get(i + 6)?]));
    let w = u32::from(u16::from_be_bytes([*jpeg.get(i + 7)?, *jpeg.get(i + 8)?]));
    Some((w, h))
}

#[tokio::test]
async fn snapshot_full_resolution_jpeg() {
    let Some(mtx) = MediaMtx::start(&[("cam", Fixture::Hevc1440p)], None) else {
        return;
    };
    let mut run = start(&mtx.url("cam"), TILE);
    let ff = wait_event(&mut run.ev, Duration::from_secs(5), is_first_frame)
        .await
        .expect("first frame");
    let jpeg = tokio::time::timeout(Duration::from_secs(5), run.handle.snapshot_jpeg(90))
        .await
        .expect("snapshot within 5 s")
        .expect("snapshot channel")
        .expect("snapshot ok");
    assert_eq!(&jpeg[..2], &[0xFF, 0xD8]);
    assert_eq!(jpeg_size(&jpeg), Some((2560, 1440)), "path {:?}", ff.path);
}

#[tokio::test]
async fn set_slot_swaps_target() {
    let Some(mtx) = MediaMtx::start(&[("cam", Fixture::H264_720p)], None) else {
        return;
    };
    let mut run = start(&mtx.url("cam"), TILE);
    wait_event(&mut run.ev, Duration::from_secs(5), is_first_frame)
        .await
        .expect("first frame");
    let a = run.slot.clone();
    wait_frame(&a).await;

    let b = Arc::new(FrameSlot::default());
    run.handle.set_slot(Some(b.clone()));
    tokio::time::sleep(Duration::from_millis(200)).await;
    let _ = a.take();
    wait_frame(&b).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(a.take().is_none(), "frames still land in the old slot");

    run.handle.set_slot(None);
    tokio::time::sleep(Duration::from_millis(200)).await;
    let _ = (a.take(), b.take());
    let f0 = run.handle.frames();
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert!(
        a.take().is_none() && b.take().is_none(),
        "hand-off without a slot"
    );
    assert!(run.handle.frames() > f0, "decoding stopped without a slot");
}

#[test]
fn resolve_secret_maps_errors() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    rt.block_on(async {
        let mem = Arc::new(InMemorySecretStore::new());
        let store: Arc<dyn SecretStore> = mem.clone();
        let cref = CredentialRef::lan("00000000-0000-0000-0000-000000000001");
        let by_ref = RtspAuth {
            username: Some("fake-user".into()),
            secret: AuthSecret::Ref(cref.clone()),
        };

        // A LAN camera may have no password: no stored secret means "connect without one".
        let missing = resolve(store.clone(), &by_ref)
            .await
            .expect("no secret is fine");
        assert!(missing.is_none());

        // Bridges keep requiring theirs.
        let bridge = RtspAuth {
            username: None,
            secret: AuthSecret::Ref(CredentialRef::bridge("fake", "acc-1", "token")),
        };
        let missing = resolve(store.clone(), &bridge).await;
        assert!(matches!(missing, Err(Error::Auth { user_action: true })));

        mem.set(&cref, &SecretString::from("FAKE-PASS".to_owned()))
            .expect("set");
        let found = resolve(store.clone(), &by_ref).await.expect("resolved");
        assert_eq!(found.expect("some").expose_secret(), "FAKE-PASS");

        mem.set_unavailable(true);
        let down = resolve(store.clone(), &by_ref).await;
        assert!(matches!(down, Err(Error::SecretStoreUnavailable(_))));

        // Ephemeral secrets never touch the store, even while it is down.
        let eph = RtspAuth {
            username: Some("fake-user".into()),
            secret: AuthSecret::Ephemeral(SecretString::from("FAKE-TOKEN".to_owned())),
        };
        let passed = resolve(store, &eph).await.expect("ephemeral");
        assert_eq!(passed.expect("some").expose_secret(), "FAKE-TOKEN");
    });
}

#[test]
fn ffmpeg_check_false_in_empty_dir() {
    assert!(!ffmpeg_available(temp_home().path()));
}

#[test]
fn ffmpeg_check_true_with_four_dlls() {
    let Some(ff) = std::env::var_os("FFMPEG_DIR") else {
        println!("SKIPPED: FFMPEG_DIR not set");
        return;
    };
    let bin = std::path::PathBuf::from(ff).join("bin");
    let dir = temp_home();
    for name in [
        "avcodec-63.dll",
        "avformat-63.dll",
        "avutil-61.dll",
        "swscale-10.dll",
        "swresample-7.dll",
    ] {
        std::fs::copy(bin.join(name), dir.path().join(name)).expect("copy dll");
    }
    assert!(ffmpeg_available(dir.path()));
    std::fs::remove_file(dir.path().join("swresample-7.dll")).expect("remove swresample");
    assert!(!ffmpeg_available(dir.path()));
}
