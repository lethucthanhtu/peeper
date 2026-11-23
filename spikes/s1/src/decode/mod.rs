//! Decode paths: CPU (`cpu`) and D3D11VA (`hw`), both producing tile-sized BGRA frames.
pub mod cpu;
pub mod d3d11;
pub(crate) mod ff;
pub mod hw;

use crate::frame::{BufPool, DecodedFrame};
use crate::metrics::TileStats;
use crate::rtsp::{AccessUnit, StreamInfo};
use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// The path a tile actually decoded on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DecodePath {
    Cpu,
    D3d11va,
}

/// What the run asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecodeMode {
    Cpu,
    Hw,
}

#[derive(Clone, Copy, Debug)]
pub struct TileSize {
    pub width: u32,
    pub height: u32,
}

impl Default for TileSize {
    fn default() -> Self {
        TileSize {
            width: 960,
            height: 540,
        }
    }
}

/// Memory knobs in architecture §4.6 order, encoded as `--knob-level`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Knobs {
    pub level: u8,
    pub bufs_per_tile: usize,
    pub queue_depth: usize,
    pub extra_hw_frames: i32,
    pub cpu_threads: u32,
}

impl Knobs {
    pub const MAX_LEVEL: u8 = 3;

    /// 0 = default; 1 = one BGRA buffer per tile; 2 = also queue 32 → 8; 3 = also
    /// `extra_hw_frames` 2 → 0.
    pub fn for_level(level: u8, cpu_threads: u32) -> Result<Knobs> {
        let (bufs_per_tile, queue_depth, extra_hw_frames) = match level {
            0 => (2, 32, 2),
            1 => (1, 32, 2),
            2 => (1, 8, 2),
            3 => (1, 8, 0),
            _ => bail!("knob level {level} out of range 0..={}", Self::MAX_LEVEL),
        };
        Ok(Knobs {
            level,
            bufs_per_tile,
            queue_depth,
            extra_hw_frames,
            cpu_threads,
        })
    }
}

pub trait TileDecoder: Send {
    fn path(&self) -> DecodePath;
    fn decode(
        &mut self,
        au: &AccessUnit,
        pool: &Arc<BufPool>,
        sink: &mut dyn FnMut(DecodedFrame),
    ) -> Result<()>;
}

pub fn open_cpu(
    info: &StreamInfo,
    tile: TileSize,
    knobs: &Knobs,
    stats: Arc<TileStats>,
) -> Result<Box<dyn TileDecoder>> {
    Ok(Box::new(cpu::CpuDecoder::open(info, tile, knobs, stats)?))
}

/// D3D11VA decode. Never falls back to the CPU path: a failure here is reported as such.
pub fn open_hw(
    dev: &Arc<d3d11::GpuDevice>,
    info: &StreamInfo,
    tile: TileSize,
    knobs: &Knobs,
    stats: Arc<TileStats>,
) -> Result<Box<dyn TileDecoder>> {
    Ok(Box::new(hw::open_hw_concrete(
        dev, info, tile, knobs, stats,
    )?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knob_levels_follow_architecture_order() {
        let t = |l| {
            let k = Knobs::for_level(l, 2).unwrap();
            assert_eq!((k.level, k.cpu_threads), (l, 2));
            (k.bufs_per_tile, k.queue_depth, k.extra_hw_frames)
        };
        assert_eq!(t(0), (2, 32, 2));
        assert_eq!(t(1), (1, 32, 2));
        assert_eq!(t(2), (1, 8, 2));
        assert_eq!(t(3), (1, 8, 0));
        assert!(Knobs::for_level(4, 2).is_err());
    }

    #[test]
    fn decode_path_serializes_lowercase() {
        assert_eq!(
            serde_json::to_string(&DecodePath::D3d11va).unwrap(),
            "\"d3d11va\""
        );
        assert_eq!(serde_json::to_string(&DecodePath::Cpu).unwrap(), "\"cpu\"");
    }
}
