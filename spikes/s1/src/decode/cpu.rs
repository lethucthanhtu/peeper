//! Software decode → swscale to tile-sized BGRA, written straight into a pooled buffer.
use super::ff::{Decoder, Recv, Scaler};
use super::{DecodePath, Knobs, TileDecoder, TileSize};
use crate::frame::{BufPool, DecodedFrame};
use crate::metrics::TileStats;
use crate::rtsp::{AccessUnit, StreamInfo};
use anyhow::{Result, bail};
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Instant;

/// Consecutive failed access units after which the decoder gives up.
pub const MAX_CONSECUTIVE_ERRORS: u32 = 50;

pub struct CpuDecoder {
    dec: Decoder,
    scaler: Scaler,
    tile: TileSize,
    stats: Arc<TileStats>,
    seq: u64,
    consecutive_errors: u32,
    /// True until the first keyframe: a mid-GOP join cannot decode P-frames yet.
    awaiting_key: bool,
}

impl CpuDecoder {
    pub fn open(
        info: &StreamInfo,
        tile: TileSize,
        knobs: &Knobs,
        stats: Arc<TileStats>,
    ) -> Result<CpuDecoder> {
        let dec = Decoder::open(info.codec, knobs.cpu_threads, &info.extradata, |_| Ok(()))?;
        Ok(CpuDecoder {
            dec,
            scaler: Scaler::default(),
            tile,
            stats,
            seq: 0,
            consecutive_errors: 0,
            awaiting_key: true,
        })
    }

    fn decode_inner(
        &mut self,
        au: &AccessUnit,
        pool: &Arc<BufPool>,
        sink: &mut dyn FnMut(DecodedFrame),
    ) -> Result<()> {
        self.dec.send(&au.data)?;
        loop {
            match self.dec.receive()? {
                Recv::Again | Recv::Eof => return Ok(()),
                Recv::Frame => {}
            }
            self.stats.frames_decoded.fetch_add(1, Relaxed);
            let Some(mut buf) = pool.get() else {
                self.stats.frames_dropped_nobuf.fetch_add(1, Relaxed);
                continue;
            };
            let t0 = Instant::now();
            // SAFETY: receive() returned Frame, so dec.frame() holds a decoded software frame.
            unsafe {
                self.scaler.scale(
                    self.dec.frame(),
                    &mut buf,
                    self.tile.width,
                    self.tile.height,
                )?
            };
            self.stats
                .copy_nanos
                .fetch_add(t0.elapsed().as_nanos() as u64, Relaxed);
            let decoded_at = Instant::now();
            let _ = self.stats.first_frame_at.set(decoded_at);
            self.seq += 1;
            sink(DecodedFrame {
                seq: self.seq,
                width: self.tile.width,
                height: self.tile.height,
                stride: self.tile.width * 4,
                data: buf,
                recv_at: au.recv_at,
                decoded_at,
            });
        }
    }
}

impl TileDecoder for CpuDecoder {
    fn path(&self) -> DecodePath {
        DecodePath::Cpu
    }

    fn decode(
        &mut self,
        au: &AccessUnit,
        pool: &Arc<BufPool>,
        sink: &mut dyn FnMut(DecodedFrame),
    ) -> Result<()> {
        if self.awaiting_key && !au.is_key {
            self.stats.aus_skipped.fetch_add(1, Relaxed);
            return Ok(());
        }
        self.awaiting_key = false;
        match self.decode_inner(au, pool, sink) {
            Ok(()) => {
                self.consecutive_errors = 0;
                Ok(())
            }
            Err(e) => {
                self.stats.decode_errors.fetch_add(1, Relaxed);
                self.consecutive_errors += 1;
                if self.consecutive_errors >= MAX_CONSECUTIVE_ERRORS {
                    bail!("{MAX_CONSECUTIVE_ERRORS} decode errors in a row, last: {e:#}");
                }
                Ok(())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rtsp::Codec;

    /// Joining mid-GOP: P-slices before the first IDR reference a PPS the decoder has not
    /// seen. They must be skipped, not counted as decode errors.
    #[test]
    fn skips_non_key_units_before_first_keyframe() {
        let info = StreamInfo {
            codec: Codec::H264,
            width: 960,
            height: 540,
            extradata: Vec::new(),
        };
        let stats = Arc::new(TileStats::default());
        let knobs = Knobs::for_level(0, 1).unwrap();
        let mut dec = CpuDecoder::open(&info, TileSize::default(), &knobs, stats.clone()).unwrap();
        let pool = BufPool::new(3840 * 540, 1);
        // Annex B non-IDR slice NAL (type 1) referencing PPS 0.
        let p_slice = vec![
            0, 0, 0, 1, 0x41, 0x9a, 0x02, 0x04, 0x08, 0x10, 0x20, 0x40, 0x80,
        ];
        for _ in 0..3 {
            let au = AccessUnit {
                data: p_slice.clone(),
                is_key: false,
                recv_at: Instant::now(),
                new_params: None,
            };
            dec.decode(&au, &pool, &mut |_| panic!("no frame expected"))
                .unwrap();
        }
        assert_eq!(stats.decode_errors.load(Relaxed), 0);
        assert_eq!(stats.aus_skipped.load(Relaxed), 3);
    }
}
