mod common;

use s1::decode::d3d11::create_device;
use s1::decode::hw::open_hw_concrete;
use s1::decode::{DecodePath, Knobs, TileDecoder, TileSize};
use s1::frame::{BufPool, DecodedFrame};
use s1::metrics::TileStats;
use s1::rtsp::RtspStream;
use s1::source::SourceSpec;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::sync_channel;
use std::time::{Duration, Instant};

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap()
}

fn connect_retry(rt: &tokio::runtime::Runtime, url: &str) -> RtspStream {
    let spec = SourceSpec::parse(url, None, None).unwrap();
    let start = Instant::now();
    loop {
        match rt.block_on(RtspStream::connect(&spec)) {
            Ok(s) => return s,
            Err(_) if start.elapsed() < Duration::from_secs(5) => {
                std::thread::sleep(Duration::from_millis(200))
            }
            Err(e) => panic!("connect failed after 5 s: {e:#}"),
        }
    }
}

/// MediaMTX → retina → D3D11VA decoder. `on_frame` returning true stops early.
/// Returns None when MediaMTX or a hardware adapter is unavailable (SKIP).
fn run_hw(
    codec: &str,
    run_for: Duration,
    mut on_frame: impl FnMut(&DecodedFrame, &s1::decode::hw::HwDecoder) -> bool,
) -> Option<Arc<TileStats>> {
    let dev = match create_device() {
        Ok(d) => d,
        Err(e) => {
            eprintln!("SKIP: no hardware D3D11 adapter ({e:#})");
            return None;
        }
    };
    let mtx = common::MediaMtx::start(codec)?;
    let rt = runtime();
    let stream = connect_retry(&rt, &mtx.url());
    let info = stream.info();
    let stats = Arc::new(TileStats::default());
    let knobs = Knobs::for_level(0, 2).unwrap();
    let mut dec =
        open_hw_concrete(&dev, &info, TileSize::default(), &knobs, stats.clone()).unwrap();
    let pool = BufPool::new(3840 * 540, knobs.bufs_per_tile);
    let (tx, rx) = sync_channel(knobs.queue_depth);
    let pump = rt.spawn(stream.pump(tx, stats.clone()));
    let deadline = Instant::now() + run_for;
    let mut stop = false;
    while !stop && Instant::now() < deadline {
        let Ok(au) = rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) else {
            break;
        };
        let mut frames = Vec::new();
        dec.decode(&au, &pool, &mut |f| frames.push(f)).unwrap();
        for f in frames {
            stop |= on_frame(&f, &dec);
        }
    }
    drop(rx);
    pump.abort();
    drop(mtx);
    Some(stats)
}

fn hw_decodes_tile_sized_bgra(codec: &str) {
    let mut checked = false;
    let stats = run_hw(codec, Duration::from_secs(5), |f, dec| {
        assert_eq!(dec.path(), DecodePath::D3d11va);
        assert_eq!((f.width, f.height, f.stride), (960, 540, 3840));
        assert_eq!(f.data.len(), 3840 * 540);
        assert!(f.decoded_at >= f.recv_at);
        let row = &f.data[270 * 3840..271 * 3840];
        let first = row[0];
        assert!(
            row.iter().any(|&b| b != first),
            "row 270 is a single byte value"
        );
        checked = true;
        true
    });
    let Some(stats) = stats else { return };
    assert!(checked, "no decoded frame within 5 s ({stats:?})");
}

#[test]
fn hw_decodes_tile_sized_bgra_h264() {
    hw_decodes_tile_sized_bgra("h264");
}

#[test]
fn hw_decodes_tile_sized_bgra_h265() {
    hw_decodes_tile_sized_bgra("h265");
}

/// Review Focus 2: the input-view cache must stay bounded by the decoder's surface pool.
#[test]
fn input_view_cache_is_bounded() {
    let mut frames = 0u32;
    let mut cache_len = 0usize;
    let stats = run_hw("h264", Duration::from_secs(25), |_, dec| {
        frames += 1;
        cache_len = dec.input_view_cache_len();
        frames >= 300
    });
    let Some(stats) = stats else { return };
    eprintln!("frames = {frames}, input view cache = {cache_len}");
    assert!(frames >= 300, "only {frames} frames in 25 s");
    assert!(cache_len <= 64, "input view cache grew to {cache_len}");
    assert_eq!(stats.decode_errors.load(Relaxed), 0);
}
