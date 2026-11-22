mod common;

use s1::metrics::TileStats;
use s1::rtsp::{Codec, RtspStream};
use s1::source::SourceSpec;
use std::sync::Arc;
use std::sync::mpsc::sync_channel;
use std::time::{Duration, Instant};

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap()
}

/// Retries `connect` for up to 5 s while the publisher comes up.
pub fn connect_retry(rt: &tokio::runtime::Runtime, url: &str) -> RtspStream {
    let spec = SourceSpec::parse(url, None, None).unwrap();
    let start = Instant::now();
    loop {
        match rt.block_on(RtspStream::connect(&spec)) {
            Ok(s) => return s,
            Err(e) if start.elapsed() < Duration::from_secs(5) => {
                let _ = e;
                std::thread::sleep(Duration::from_millis(200));
            }
            Err(e) => panic!("connect failed after 5 s: {e:#}"),
        }
    }
}

fn receives_keyframe(codec: &str, want: Codec) {
    let Some(mtx) = common::MediaMtx::start(codec) else {
        return;
    };
    let rt = runtime();
    let stream = connect_retry(&rt, &mtx.url());
    let info = stream.info();
    assert_eq!(info.codec, want);
    assert_eq!((info.width, info.height), (2560, 1440));

    let (tx, rx) = sync_channel(32);
    let stats = Arc::new(TileStats::default());
    let pump = rt.spawn(stream.pump(tx, stats.clone()));
    let start = Instant::now();
    let deadline = start + Duration::from_secs(5);
    let mut got_key = false;
    while Instant::now() < deadline {
        match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(au) if au.is_key => {
                // FrameFormat::SIMPLE: Annex B start codes.
                assert!(
                    au.data.starts_with(&[0, 0, 1]) || au.data.starts_with(&[0, 0, 0, 1]),
                    "not Annex B: {:02x?}",
                    &au.data[..au.data.len().min(8)]
                );
                got_key = true;
                break;
            }
            Ok(_) => {}
            Err(_) => break,
        }
    }
    assert!(got_key, "no keyframe within 5 s ({:?})", start.elapsed());
    drop(rx);
    pump.abort();
    drop(mtx);
}

#[test]
fn receives_keyframe_from_mediamtx_h264() {
    receives_keyframe("h264", Codec::H264);
}

#[test]
fn receives_keyframe_from_mediamtx_h265() {
    receives_keyframe("h265", Codec::H265);
}
