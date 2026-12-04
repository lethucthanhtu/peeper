//! Owner: T11. Decode path types and the per-stream path selection (arch section 4.2).

use std::collections::HashSet;
use std::sync::Mutex;

use camdeck_core::caps::{CapabilityKind, Codec, DecodeMode, StreamId};
use camdeck_core::error::Error;

use crate::session::{Hint, StateKind};

/// DXGI vendor id of the Microsoft Basic Render Driver (WARP).
pub const WARP_VENDOR_ID: u32 = 0x1414;

/// Where a stream is decoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DecodePath {
    /// FFmpeg D3D11VA on the shared GPU device.
    Hw,
    /// FFmpeg software decode plus swscale.
    Cpu,
}

/// Read-only per-tile view that the runner (T17) publishes and the UI draws.
#[derive(Clone, Debug, PartialEq)]
pub struct TileView {
    pub state: StateKind,
    pub path: Option<DecodePath>,
    pub hint: Option<Hint>,
    pub stream: StreamId,
    /// The pending automatic retry while the tile is reconnecting (ADR-0035).
    pub retry: Option<Retry>,
}

/// When a failed tile tries again on its own, and how many tries came before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Retry {
    /// Consecutive failed attempts so far, starting at 1.
    pub attempt: u32,
    /// When the next attempt starts.
    pub at: std::time::Instant,
}

/// The GPU adapter behind the D3D11 device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdapterInfo {
    pub vendor_id: u32,
    /// `DXGI_ADAPTER_FLAG_SOFTWARE` was set.
    pub software: bool,
    pub name: String,
}

impl AdapterInfo {
    /// WARP and anything flagged as a software adapter never get the hardware path.
    pub fn is_software(&self) -> bool {
        self.software || self.vendor_id == WARP_VENDOR_ID
    }
}

/// Codec profile as read from the first SPS. `Other` covers every profile without a
/// dedicated D3D11VA check (for H.264 that includes Baseline and Main, which the H.264
/// VLD decoder also handles).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Profile {
    H264High,
    HevcMain,
    HevcMain10,
    Other,
}

/// What the GPU can do. The real one is `d3d::D3d11Probe`; tests use fakes.
pub trait GpuProbe {
    /// The adapter of the D3D11 device. An error means the device could not be created.
    fn adapter(&self) -> Result<AdapterInfo, Error>;
    /// `CheckVideoDecoderFormat` (and a decoder config) exists for this codec, profile and size.
    fn supports(&self, codec: Codec, profile: Profile, w: u32, h: u32) -> bool;
}

/// `CAMDECK_DECODE=cpu` (case-insensitive) forces the CPU path.
pub fn env_forces_cpu() -> bool {
    std::env::var("CAMDECK_DECODE").is_ok_and(|v| v.trim().eq_ignore_ascii_case("cpu"))
}

/// Picks the decode path for one stream open (arch section 4.2, steps 1, 2, 3 and 5).
/// Step 4 (hardware open plus first frame) is the caller's: on failure it falls back to
/// the CPU path and logs through [`HwFallbackLog::warn_once`].
pub fn select_path(
    cfg: DecodeMode,
    env_cpu: bool,
    probe: &dyn GpuProbe,
    codec: Option<Codec>,
    profile: Profile,
    w: u32,
    h: u32,
) -> Result<DecodePath, Error> {
    let Some(codec) = codec else {
        return Err(Error::NotSupported {
            capability: CapabilityKind::Live,
        });
    };
    if cfg == DecodeMode::Cpu || env_cpu {
        return Ok(DecodePath::Cpu);
    }
    let adapter = match probe.adapter() {
        Ok(a) => a,
        Err(e) => {
            tracing::info!(error = %e, "no D3D11 device; using the CPU decode path");
            return Ok(DecodePath::Cpu);
        }
    };
    if adapter.is_software() {
        tracing::info!(adapter = %adapter.name, "software GPU adapter; using the CPU decode path");
        return Ok(DecodePath::Cpu);
    }
    if !probe.supports(codec, profile, w, h) {
        tracing::info!(
            adapter = %adapter.name, ?codec, ?profile, w, h,
            "no D3D11VA decoder for this stream; using the CPU decode path"
        );
        return Ok(DecodePath::Cpu);
    }
    Ok(DecodePath::Hw)
}

/// One WARN per (adapter, codec, profile) per run for hardware open failures.
#[derive(Debug, Default)]
pub struct HwFallbackLog {
    seen: Mutex<HashSet<(String, Codec, Profile)>>,
}

impl HwFallbackLog {
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns `true` (and logs the WARN) the first time this triplet is seen.
    pub fn warn_once(&self, adapter: &str, codec: Codec, profile: Profile) -> bool {
        let first = self.seen.lock().unwrap_or_else(|p| p.into_inner()).insert((
            adapter.to_owned(),
            codec,
            profile,
        ));
        if first {
            tracing::warn!(
                adapter,
                ?codec,
                ?profile,
                "hardware decode failed; this stream falls back to the CPU path"
            );
        }
        first
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FakeProbe {
        adapter: Result<AdapterInfo, Error>,
        hevc10: bool,
    }

    impl GpuProbe for FakeProbe {
        fn adapter(&self) -> Result<AdapterInfo, Error> {
            self.adapter.clone()
        }
        fn supports(&self, _codec: Codec, profile: Profile, _w: u32, _h: u32) -> bool {
            profile != Profile::HevcMain10 || self.hevc10
        }
    }

    struct PanicProbe;

    impl GpuProbe for PanicProbe {
        fn adapter(&self) -> Result<AdapterInfo, Error> {
            panic!("probe must not be called")
        }
        fn supports(&self, _: Codec, _: Profile, _: u32, _: u32) -> bool {
            panic!("probe must not be called")
        }
    }

    fn adapter(vendor_id: u32, software: bool) -> AdapterInfo {
        AdapterInfo {
            vendor_id,
            software,
            name: "Fake GPU".into(),
        }
    }

    fn good_probe() -> FakeProbe {
        FakeProbe {
            adapter: Ok(adapter(0x10DE, false)),
            hevc10: true,
        }
    }
    fn warp_probe() -> FakeProbe {
        FakeProbe {
            adapter: Ok(adapter(WARP_VENDOR_ID, false)),
            hevc10: true,
        }
    }
    fn soft_flag_probe() -> FakeProbe {
        FakeProbe {
            adapter: Ok(adapter(0x10DE, true)),
            hevc10: true,
        }
    }
    fn no_hevc10_probe() -> FakeProbe {
        FakeProbe {
            adapter: Ok(adapter(0x8086, false)),
            hevc10: false,
        }
    }
    fn no_device_probe() -> FakeProbe {
        FakeProbe {
            adapter: Err(Error::Internal("no hardware DXGI adapter".into())),
            hevc10: true,
        }
    }

    fn h264() -> Option<Codec> {
        Some(Codec::H264)
    }

    const W: u32 = 2560;
    const H: u32 = 1440;

    #[test]
    fn path_selection_order() {
        use DecodeMode::{Auto, Cpu};
        let hi = Profile::H264High;
        assert_eq!(
            select_path(Cpu, false, &PanicProbe, h264(), hi, W, H),
            Ok(DecodePath::Cpu)
        );
        assert_eq!(
            select_path(Auto, true, &PanicProbe, h264(), hi, W, H),
            Ok(DecodePath::Cpu)
        );
        assert_eq!(
            select_path(Auto, false, &warp_probe(), h264(), hi, W, H),
            Ok(DecodePath::Cpu)
        );
        assert_eq!(
            select_path(Auto, false, &soft_flag_probe(), h264(), hi, W, H),
            Ok(DecodePath::Cpu)
        );
        assert_eq!(
            select_path(Auto, false, &no_device_probe(), h264(), hi, W, H),
            Ok(DecodePath::Cpu)
        );
        assert_eq!(
            select_path(
                Auto,
                false,
                &no_hevc10_probe(),
                Some(Codec::H265),
                Profile::HevcMain10,
                W,
                H
            ),
            Ok(DecodePath::Cpu)
        );
        assert_eq!(
            select_path(
                Auto,
                false,
                &no_hevc10_probe(),
                Some(Codec::H265),
                Profile::HevcMain,
                W,
                H
            ),
            Ok(DecodePath::Hw)
        );
        assert_eq!(
            select_path(Auto, false, &good_probe(), h264(), hi, W, H),
            Ok(DecodePath::Hw)
        );
        assert!(matches!(
            select_path(Auto, false, &good_probe(), None, Profile::Other, W, H),
            Err(Error::NotSupported { .. })
        ));
        assert!(matches!(
            select_path(Cpu, false, &PanicProbe, None, Profile::Other, W, H),
            Err(Error::NotSupported { .. })
        ));
    }

    #[test]
    fn hw_fallback_warns_once_per_triplet() {
        let log = HwFallbackLog::new();
        assert!(log.warn_once("GPU A", Codec::H265, Profile::HevcMain));
        assert!(!log.warn_once("GPU A", Codec::H265, Profile::HevcMain));
        assert!(log.warn_once("GPU A", Codec::H264, Profile::HevcMain));
        assert!(log.warn_once("GPU A", Codec::H265, Profile::HevcMain10));
        assert!(log.warn_once("GPU B", Codec::H265, Profile::HevcMain));
    }

    #[test]
    fn warp_and_software_flag_are_software() {
        assert!(adapter(WARP_VENDOR_ID, false).is_software());
        assert!(adapter(0x10DE, true).is_software());
        assert!(!adapter(0x10DE, false).is_software());
    }
}
