//! Decode path types and the per-stream path selection (arch section 4.2).

use std::collections::HashSet;
use std::sync::Mutex;

use camdeck_core::caps::{CapabilityKind, Codec, DecodeMode, StreamId};
use camdeck_core::error::Error;
use camdeck_core::sync::lock;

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

/// Read-only per-tile view that the runner publishes and the UI draws.
#[derive(Clone, Debug, PartialEq)]
pub struct TileView {
    pub state: StateKind,
    pub path: Option<DecodePath>,
    /// What decodes the stream right now: the GPU adapter, or the CPU and why. `None` until
    /// the first frame. `path` is always `decoder.map(|d| d.path())` once it is set.
    pub decoder: Option<DecoderInfo>,
    pub hint: Option<Hint>,
    pub stream: StreamId,
    /// The pending automatic retry while the tile is reconnecting (ADR-0035).
    pub retry: Option<Retry>,
}

/// The decoder behind a tile (Settings status line and the F3 overlay).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DecoderInfo {
    /// D3D11VA on this adapter. `adapter_fallback`: the chosen GPU (`decode_adapter`) was not
    /// found, so the default adapter is used.
    Gpu {
        adapter: String,
        adapter_fallback: bool,
    },
    /// Software decode, and why.
    Cpu(CpuReason),
}

impl DecoderInfo {
    pub fn path(&self) -> DecodePath {
        match self {
            DecoderInfo::Gpu { .. } => DecodePath::Hw,
            DecoderInfo::Cpu(_) => DecodePath::Cpu,
        }
    }
}

/// Why a stream decodes on the CPU.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CpuReason {
    /// Decoding is set to CPU.
    ModeCpu,
    /// `CAMDECK_DECODE=cpu` (dev override; wins over every mode).
    EnvOverride,
    /// No hardware GPU (no DXGI adapter, or the D3D11 device could not be created).
    NoHardwareGpu,
    /// The adapter is WARP or flagged as a software adapter.
    SoftwareAdapter,
    /// The GPU has no decoder for this codec and profile.
    Unsupported { codec: Codec, profile: Profile },
    /// The hardware decoder failed to open.
    OpenFailed(String),
    /// The hardware decoder opened but produced no frame.
    NoFirstFrame,
    /// The GPU device was lost and recovery gave up (or is running).
    DeviceLost,
}

impl CpuReason {
    /// A reason to colour as a warning: the user asked for the GPU (`mode`) and did not get it.
    /// Auto falls back quietly; the CPU mode and the dev override are what was asked for.
    pub fn is_warning(&self, mode: DecodeMode) -> bool {
        mode == DecodeMode::Gpu && !matches!(self, CpuReason::ModeCpu | CpuReason::EnvOverride)
    }
}

impl std::fmt::Display for CpuReason {
    /// English, for logs. The UI translates from the variant.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CpuReason::ModeCpu => f.write_str("Decoding is set to CPU"),
            CpuReason::EnvOverride => f.write_str("forced by CAMDECK_DECODE"),
            CpuReason::NoHardwareGpu => f.write_str("no hardware GPU"),
            CpuReason::SoftwareAdapter => f.write_str("software GPU adapter"),
            CpuReason::Unsupported { codec, profile } => {
                write!(f, "{codec:?} {profile:?} not supported by this GPU")
            }
            CpuReason::OpenFailed(e) => write!(f, "GPU decoder failed to open: {e}"),
            CpuReason::NoFirstFrame => f.write_str("GPU decoder produced no frame"),
            CpuReason::DeviceLost => f.write_str("GPU device lost"),
        }
    }
}

/// A hardware GPU the user can pick (Settings > Decoding).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GpuAdapter {
    /// Stable across boots, see [`adapter_id`]. This is what `decode_adapter` stores.
    pub id: String,
    pub name: String,
    pub vendor_id: u32,
}

/// The DXGI identity of one hardware adapter, as read from `DXGI_ADAPTER_DESC1`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DxgiIdentity {
    pub vendor_id: u32,
    pub device_id: u32,
    pub subsys_id: u32,
    pub revision: u32,
    pub name: String,
}

/// The stable adapter id: lowercase hex `vendor-device-subsys-revision`
/// (`10de-2484-146b1458-a1`). `ordinal` is how many identical cards (same four values) come
/// before this one in DXGI order: 0 for the first (no suffix), `n` >= 1 appends `#n`. The
/// LUID is never used: it changes every boot.
pub fn adapter_id(vendor: u32, device: u32, subsys: u32, revision: u32, ordinal: u32) -> String {
    let base = format!("{vendor:04x}-{device:04x}-{subsys:08x}-{revision:02x}");
    if ordinal == 0 {
        base
    } else {
        format!("{base}#{ordinal}")
    }
}

/// Ids for hardware adapters in DXGI order; identical cards get `#1`, `#2`, ...
pub fn gpu_adapters(found: &[DxgiIdentity]) -> Vec<GpuAdapter> {
    let mut seen: Vec<((u32, u32, u32, u32), u32)> = Vec::new();
    found
        .iter()
        .map(|a| {
            let key = (a.vendor_id, a.device_id, a.subsys_id, a.revision);
            let ordinal = match seen.iter_mut().find(|(k, _)| *k == key) {
                Some((_, n)) => {
                    *n += 1;
                    *n
                }
                None => {
                    seen.push((key, 0));
                    0
                }
            };
            GpuAdapter {
                id: adapter_id(key.0, key.1, key.2, key.3, ordinal),
                name: a.name.clone(),
                vendor_id: a.vendor_id,
            }
        })
        .collect()
}

/// The index of the adapter to use and whether the saved choice was missing. `None` for
/// `preferred` means the system default (the first adapter). A saved id that is not in
/// `adapters` falls back to the first one and reports `true`. `None` when there is no adapter.
pub fn resolve_adapter(adapters: &[GpuAdapter], preferred: Option<&str>) -> Option<(usize, bool)> {
    if adapters.is_empty() {
        return None;
    }
    match preferred {
        None => Some((0, false)),
        Some(id) => match adapters.iter().position(|a| a.id == id) {
            Some(i) => Some((i, false)),
            None => Some((0, true)),
        },
    }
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

/// The outcome of path selection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PathChoice {
    Hw,
    Cpu(CpuReason),
}

impl PathChoice {
    pub fn path(&self) -> DecodePath {
        match self {
            PathChoice::Hw => DecodePath::Hw,
            PathChoice::Cpu(_) => DecodePath::Cpu,
        }
    }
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
    select_decode(cfg, env_cpu, probe, codec, profile, w, h).map(|c| c.path())
}

/// [`select_path`] with the reason for the CPU path. GPU mode asks for the hardware decoder,
/// so a CPU result there is logged as a warning; Auto falls back quietly (info). The
/// environment override wins over every mode.
pub fn select_decode(
    cfg: DecodeMode,
    env_cpu: bool,
    probe: &dyn GpuProbe,
    codec: Option<Codec>,
    profile: Profile,
    w: u32,
    h: u32,
) -> Result<PathChoice, Error> {
    let Some(codec) = codec else {
        return Err(Error::NotSupported {
            capability: CapabilityKind::Live,
        });
    };
    let cpu = |reason: CpuReason| {
        log_cpu(cfg, &reason);
        Ok(PathChoice::Cpu(reason))
    };
    if env_cpu {
        return cpu(CpuReason::EnvOverride);
    }
    if cfg == DecodeMode::Cpu {
        return cpu(CpuReason::ModeCpu);
    }
    let adapter = match probe.adapter() {
        Ok(a) => a,
        Err(e) => {
            tracing::debug!(error = %e, "no D3D11 device");
            return cpu(CpuReason::NoHardwareGpu);
        }
    };
    if adapter.is_software() {
        return cpu(CpuReason::SoftwareAdapter);
    }
    if !probe.supports(codec, profile, w, h) {
        tracing::debug!(adapter = %adapter.name, w, h, "no D3D11VA decoder for this stream");
        return cpu(CpuReason::Unsupported { codec, profile });
    }
    Ok(PathChoice::Hw)
}

/// Step 4 of path selection: runs the hardware open for a [`PathChoice::Hw`] choice. Returns
/// what decodes the stream and the opened decoder, or the CPU reason when the open fails
/// ([`CpuReason::OpenFailed`]). One attempt, no retry: the next stream open tries again.
/// A [`PathChoice::Cpu`] choice never calls `open_hw`.
pub fn open_hw<T>(
    choice: PathChoice,
    adapter: &str,
    adapter_fallback: bool,
    open_hw: impl FnOnce() -> Result<T, String>,
) -> (DecoderInfo, Option<T>) {
    match choice {
        PathChoice::Cpu(reason) => (DecoderInfo::Cpu(reason), None),
        PathChoice::Hw => match open_hw() {
            Ok(hw) => (
                DecoderInfo::Gpu {
                    adapter: adapter.to_owned(),
                    adapter_fallback,
                },
                Some(hw),
            ),
            Err(e) => (DecoderInfo::Cpu(CpuReason::OpenFailed(e)), None),
        },
    }
}

fn log_cpu(cfg: DecodeMode, reason: &CpuReason) {
    if reason.is_warning(cfg) {
        tracing::warn!(%reason, "GPU decoding is on but this stream uses the CPU decode path");
    } else {
        tracing::info!(%reason, "using the CPU decode path");
    }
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
        let first = lock(&self.seen).insert((adapter.to_owned(), codec, profile));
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

    fn choose(mode: DecodeMode, env_cpu: bool, probe: &dyn GpuProbe, p: Profile) -> PathChoice {
        select_decode(mode, env_cpu, probe, Some(Codec::H265), p, W, H).unwrap()
    }

    #[test]
    fn cpu_reasons_for_every_way_to_land_on_the_cpu() {
        use DecodeMode::{Auto, Cpu, Gpu};
        let main = Profile::HevcMain;
        assert_eq!(
            choose(Cpu, false, &PanicProbe, main),
            PathChoice::Cpu(CpuReason::ModeCpu)
        );
        // The environment override wins over every mode, and over mode CPU.
        for mode in [Auto, Gpu, Cpu] {
            assert_eq!(
                choose(mode, true, &PanicProbe, main),
                PathChoice::Cpu(CpuReason::EnvOverride)
            );
        }
        assert_eq!(
            choose(Gpu, false, &no_device_probe(), main),
            PathChoice::Cpu(CpuReason::NoHardwareGpu)
        );
        assert_eq!(
            choose(Gpu, false, &warp_probe(), main),
            PathChoice::Cpu(CpuReason::SoftwareAdapter)
        );
        assert_eq!(
            choose(Auto, false, &soft_flag_probe(), main),
            PathChoice::Cpu(CpuReason::SoftwareAdapter)
        );
        assert_eq!(
            choose(Gpu, false, &no_hevc10_probe(), Profile::HevcMain10),
            PathChoice::Cpu(CpuReason::Unsupported {
                codec: Codec::H265,
                profile: Profile::HevcMain10
            })
        );
        assert_eq!(
            choose(Gpu, false, &good_probe(), Profile::HevcMain10),
            PathChoice::Hw
        );
        assert_eq!(choose(Auto, false, &good_probe(), main), PathChoice::Hw);
    }

    #[test]
    fn gpu_mode_falls_back_with_a_warning_reason_but_auto_is_quiet() {
        use DecodeMode::{Auto, Cpu, Gpu};
        let unsupported = CpuReason::Unsupported {
            codec: Codec::H265,
            profile: Profile::HevcMain10,
        };
        for r in [
            CpuReason::NoHardwareGpu,
            CpuReason::SoftwareAdapter,
            unsupported,
            CpuReason::OpenFailed("driver".into()),
            CpuReason::NoFirstFrame,
            CpuReason::DeviceLost,
        ] {
            assert!(r.is_warning(Gpu), "{r}");
            assert!(!r.is_warning(Auto), "{r}");
            assert!(!r.is_warning(Cpu), "{r}");
        }
        // What the user asked for is never a warning.
        assert!(!CpuReason::ModeCpu.is_warning(Gpu));
        assert!(!CpuReason::EnvOverride.is_warning(Gpu));
    }

    #[test]
    fn select_path_keeps_returning_the_plain_path() {
        assert_eq!(
            select_path(
                DecodeMode::Gpu,
                false,
                &warp_probe(),
                h264(),
                Profile::H264High,
                W,
                H
            ),
            Ok(DecodePath::Cpu)
        );
        assert!(matches!(
            select_decode(
                DecodeMode::Gpu,
                false,
                &good_probe(),
                None,
                Profile::Other,
                W,
                H
            ),
            Err(Error::NotSupported { .. })
        ));
    }

    #[test]
    fn decoder_info_path_follows_the_variant() {
        let gpu = DecoderInfo::Gpu {
            adapter: "GPU".into(),
            adapter_fallback: false,
        };
        assert_eq!(gpu.path(), DecodePath::Hw);
        assert_eq!(DecoderInfo::Cpu(CpuReason::ModeCpu).path(), DecodePath::Cpu);
    }

    #[test]
    fn adapter_id_is_lowercase_hex_and_stable() {
        assert_eq!(
            adapter_id(0x10DE, 0x2484, 0x146B_1458, 0xA1, 0),
            "10de-2484-146b1458-a1"
        );
        // Zero padding keeps the width fixed.
        assert_eq!(
            adapter_id(0x8086, 0x46, 0x1, 0x0, 0),
            "8086-0046-00000001-00"
        );
        // Same input, same id (no LUID, no clock).
        assert_eq!(
            adapter_id(0x10DE, 0x2484, 0x146B_1458, 0xA1, 0),
            adapter_id(0x10DE, 0x2484, 0x146B_1458, 0xA1, 0)
        );
    }

    #[test]
    fn identical_cards_get_an_ordinal_suffix() {
        assert_eq!(
            adapter_id(0x10DE, 0x2484, 0x146B_1458, 0xA1, 1),
            "10de-2484-146b1458-a1#1"
        );
        let card = |vendor_id, name: &str| DxgiIdentity {
            vendor_id,
            device_id: 0x2484,
            subsys_id: 0x146B_1458,
            revision: 0xA1,
            name: name.into(),
        };
        let list = gpu_adapters(&[
            card(0x10DE, "RTX A"),
            card(0x8086, "Intel"),
            card(0x10DE, "RTX B"),
            card(0x10DE, "RTX C"),
        ]);
        let ids: Vec<&str> = list.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "10de-2484-146b1458-a1",
                "8086-2484-146b1458-a1",
                "10de-2484-146b1458-a1#1",
                "10de-2484-146b1458-a1#2"
            ]
        );
        assert_eq!(list[2].name, "RTX B");
        assert_eq!(list[1].vendor_id, 0x8086);
    }

    #[test]
    fn saved_adapter_resolves_or_falls_back_to_the_default() {
        let list = gpu_adapters(&[
            DxgiIdentity {
                vendor_id: 0x8086,
                device_id: 1,
                subsys_id: 2,
                revision: 3,
                name: "Intel".into(),
            },
            DxgiIdentity {
                vendor_id: 0x10DE,
                device_id: 4,
                subsys_id: 5,
                revision: 6,
                name: "NVIDIA".into(),
            },
        ]);
        assert_eq!(resolve_adapter(&list, None), Some((0, false)));
        assert_eq!(resolve_adapter(&list, Some(&list[1].id)), Some((1, false)));
        assert_eq!(resolve_adapter(&list, Some("dead-beef")), Some((0, true)));
        assert_eq!(resolve_adapter(&[], Some("dead-beef")), None);
        assert_eq!(resolve_adapter(&[], None), None);
    }

    #[test]
    fn hardware_open_failure_falls_back_once_with_the_reason() {
        let mut calls = 0;
        let (info, hw) = open_hw(PathChoice::Hw, "GPU", false, || {
            calls += 1;
            Err::<(), _>("E_FAIL".to_owned())
        });
        assert_eq!(calls, 1); // one attempt, no retry loop
        assert!(hw.is_none());
        assert_eq!(
            info,
            DecoderInfo::Cpu(CpuReason::OpenFailed("E_FAIL".into()))
        );
        assert!(
            CpuReason::OpenFailed("E_FAIL".into()).is_warning(DecodeMode::Gpu),
            "GPU mode shows the failure as a warning"
        );

        let (info, hw) = open_hw(PathChoice::Hw, "GPU", true, || Ok::<_, String>(7));
        assert_eq!(hw, Some(7));
        assert_eq!(
            info,
            DecoderInfo::Gpu {
                adapter: "GPU".into(),
                adapter_fallback: true
            }
        );

        // A CPU choice never calls the opener.
        let (info, hw) = open_hw::<u8>(PathChoice::Cpu(CpuReason::ModeCpu), "GPU", false, || {
            panic!("must not open the GPU")
        });
        assert!(hw.is_none() && info == DecoderInfo::Cpu(CpuReason::ModeCpu));
    }
}
