mod common;

use s1::decode::{DecodePath, Knobs, TileSize, open_cpu};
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

/// Runs MediaMTX → retina → CPU decoder for `run_for`, calling `on_frame` for each frame.
/// Returns the tile stats. `on_frame` returning true stops early.
fn run_cpu(
    codec: &str,
    run_for: Duration,
    mut on_frame: impl FnMut(&DecodedFrame, &dyn s1::decode::TileDecoder) -> bool,
) -> Option<Arc<TileStats>> {
    let mtx = common::MediaMtx::start(codec)?;
    let rt = runtime();
    let stream = connect_retry(&rt, &mtx.url());
    let info = stream.info();
    let stats = Arc::new(TileStats::default());
    let knobs = Knobs::for_level(0, 2).unwrap();
    let mut dec = open_cpu(&info, TileSize::default(), &knobs, stats.clone()).unwrap();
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
            stop |= on_frame(&f, dec.as_ref());
        }
    }
    drop(rx);
    pump.abort();
    drop(mtx);
    Some(stats)
}

fn cpu_decodes_tile_sized_bgra(codec: &str) {
    let mut checked = false;
    let stats = run_cpu(codec, Duration::from_secs(5), |f, dec| {
        assert_eq!(dec.path(), DecodePath::Cpu);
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
fn cpu_decodes_tile_sized_bgra_h264() {
    cpu_decodes_tile_sized_bgra("h264");
}

#[test]
fn cpu_decodes_tile_sized_bgra_h265() {
    cpu_decodes_tile_sized_bgra("h265");
}

/// Review Focus 3: the 30 s file loop must not stall retina or the decoder.
#[test]
#[ignore]
fn cpu_decode_survives_file_loop() {
    for codec in ["h264", "h265"] {
        let start = Instant::now();
        let mut late = 0u32;
        let stats = run_cpu(codec, Duration::from_secs(40), |_, _| {
            if start.elapsed() >= Duration::from_secs(35) {
                late += 1;
            }
            false
        });
        let Some(stats) = stats else { return };
        let errors = stats.decode_errors.load(Relaxed);
        eprintln!("{codec}: frames in last 5 s = {late}, decode_errors = {errors}");
        assert!(late >= 60, "{codec}: only {late} frames in the last 5 s");
        assert!(errors <= 2, "{codec}: {errors} decode errors");
    }
}
