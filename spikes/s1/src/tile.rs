//! One tile: RTSP connect + pump on the tokio runtime, a decoder thread, a latest-wins slot.
//! No reconnect in S1: the first error is stored and the tile stops.
use crate::decode::d3d11::GpuDevice;
use crate::decode::{DecodeMode, DecodePath, Knobs, TileDecoder, TileSize, open_cpu, open_hw};
use crate::frame::{BufPool, FrameSlot, RepaintFn};
use crate::metrics::TileStats;
use crate::rtsp::{AccessUnit, RtspStream, StreamInfo};
use crate::source::SourceSpec;
use anyhow::{Result, anyhow};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{Receiver, sync_channel};
use std::sync::{Arc, Mutex, OnceLock};

pub struct TileHandle {
    pub slot: Arc<FrameSlot>,
    pub stats: Arc<TileStats>,
    pub path_used: Arc<OnceLock<DecodePath>>,
    pub info: Arc<OnceLock<Arc<StreamInfo>>>,
    pub error: Arc<Mutex<Option<String>>>,
    pub source_label: String,
}

/// Everything the decoder thread writes to.
#[derive(Clone)]
struct Outputs {
    slot: Arc<FrameSlot>,
    stats: Arc<TileStats>,
    path_used: Arc<OnceLock<DecodePath>>,
    repaint: RepaintFn,
}

fn set_error(error: &Mutex<Option<String>>, spec: &SourceSpec, e: &anyhow::Error) {
    let mut g = error.lock().unwrap();
    if g.is_none() {
        *g = Some(spec.scrub(&format!("{e:#}")));
    }
}

/// Decodes AUs until the channel closes. Opens the decoder on the first AU and reopens it
/// whenever an AU carries new parameters.
fn decode_loop(
    rx: Receiver<AccessUnit>,
    mut info: Arc<StreamInfo>,
    mut open: impl FnMut(&StreamInfo) -> Result<Box<dyn TileDecoder>>,
    pool: Arc<BufPool>,
    out: Outputs,
) -> Result<()> {
    let mut dec: Option<Box<dyn TileDecoder>> = None;
    for au in rx {
        if let Some(p) = &au.new_params {
            info = p.clone();
            dec = None;
        }
        let d = match &mut dec {
            Some(d) => d,
            None => {
                let d = open(&info)?;
                let _ = out.path_used.set(d.path());
                dec.insert(d)
            }
        };
        d.decode(&au, &pool, &mut |f| {
            if out.slot.put(f) {
                out.stats.frames_dropped_slot.fetch_add(1, Relaxed);
            }
            (out.repaint)();
        })?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub fn start_tile(
    rt: &tokio::runtime::Handle,
    index: usize,
    spec: SourceSpec,
    mode: DecodeMode,
    gpu: Option<Arc<GpuDevice>>,
    knobs: Knobs,
    tile: TileSize,
    repaint: RepaintFn,
) -> TileHandle {
    let h = TileHandle {
        slot: Arc::new(FrameSlot::new()),
        stats: Arc::new(TileStats::default()),
        path_used: Arc::new(OnceLock::new()),
        info: Arc::new(OnceLock::new()),
        error: Arc::new(Mutex::new(None)),
        source_label: spec.redacted(index),
    };
    let out = Outputs {
        slot: h.slot.clone(),
        stats: h.stats.clone(),
        path_used: h.path_used.clone(),
        repaint,
    };
    let (info_lock, error) = (h.info.clone(), h.error.clone());
    rt.spawn(async move {
        let stream = match RtspStream::connect(&spec).await {
            Ok(s) => s,
            Err(e) => return set_error(&error, &spec, &e),
        };
        let info = stream.info();
        let _ = info_lock.set(info.clone());
        let (tx, rx) = sync_channel(knobs.queue_depth);
        let stats = out.stats.clone();
        let (dec_error, dec_spec) = (error.clone(), spec.clone());
        let spawned = std::thread::Builder::new()
            .name(format!("decode-{index}"))
            .spawn(move || {
                let pool = BufPool::new(
                    tile.width as usize * 4 * tile.height as usize,
                    knobs.bufs_per_tile,
                );
                let stats = out.stats.clone();
                let open = |i: &StreamInfo| match mode {
                    DecodeMode::Cpu => open_cpu(i, tile, &knobs, stats.clone()),
                    DecodeMode::Hw => match &gpu {
                        Some(g) => open_hw(g, i, tile, &knobs, stats.clone()),
                        None => Err(anyhow!("hardware decode requested without a D3D11 device")),
                    },
                };
                if let Err(e) = decode_loop(rx, info, open, pool, out) {
                    set_error(&dec_error, &dec_spec, &e);
                }
            });
        if let Err(e) = spawned {
            return set_error(&error, &spec, &e.into());
        }
        match stream.pump(tx, stats).await {
            Ok(()) => set_error(&error, &spec, &anyhow!("stream ended")),
            Err(e) => set_error(&error, &spec, &e),
        }
    });
    h
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::DecodedFrame;
    use crate::rtsp::Codec;
    use std::time::Instant;

    /// Emits `n` frames per AU, taking buffers from the pool like the real decoders.
    struct Fake {
        n: usize,
        stats: Arc<TileStats>,
    }

    impl TileDecoder for Fake {
        fn path(&self) -> DecodePath {
            DecodePath::Cpu
        }
        fn decode(
            &mut self,
            au: &AccessUnit,
            pool: &Arc<BufPool>,
            sink: &mut dyn FnMut(DecodedFrame),
        ) -> Result<()> {
            for seq in 0..self.n as u64 {
                let Some(data) = pool.get() else {
                    self.stats.frames_dropped_nobuf.fetch_add(1, Relaxed);
                    continue;
                };
                sink(DecodedFrame {
                    seq,
                    width: 2,
                    height: 1,
                    stride: 8,
                    data,
                    recv_at: au.recv_at,
                    decoded_at: Instant::now(),
                });
            }
            Ok(())
        }
    }

    #[test]
    fn decoder_thread_drops_when_pool_empty() {
        let stats = Arc::new(TileStats::default());
        let out = Outputs {
            slot: Arc::new(FrameSlot::new()),
            stats: stats.clone(),
            path_used: Arc::new(OnceLock::new()),
            repaint: Arc::new(|| {}),
        };
        let info = Arc::new(StreamInfo {
            codec: Codec::H264,
            width: 2,
            height: 1,
            extradata: Vec::new(),
        });
        let (tx, rx) = sync_channel(1);
        tx.send(AccessUnit {
            data: vec![0],
            is_key: true,
            recv_at: Instant::now(),
            new_params: None,
        })
        .unwrap();
        drop(tx);
        let s = stats.clone();
        let open = move |_: &StreamInfo| -> Result<Box<dyn TileDecoder>> {
            Ok(Box::new(Fake {
                n: 10,
                stats: s.clone(),
            }))
        };
        decode_loop(rx, info, open, BufPool::new(8, 1), out.clone()).unwrap();
        let dropped =
            stats.frames_dropped_slot.load(Relaxed) + stats.frames_dropped_nobuf.load(Relaxed);
        assert_eq!(dropped, 9);
        assert_eq!(out.path_used.get(), Some(&DecodePath::Cpu));
        assert!(out.slot.take().is_some());
    }
}
