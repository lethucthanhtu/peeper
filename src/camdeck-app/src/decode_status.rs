//! What is decoding right now, summed over the running tiles (Settings > Decoding status line).
//!
//! Pure: the UI formats the numbers, this only counts. Each tile publishes a
//! [`DecoderInfo`] in its `TileView`; tiles that have not shown a frame yet have none and are
//! not counted.

use camdeck_core::caps::DecodeMode;
use camdeck_media::path::{CpuReason, DecoderInfo, GpuAdapter, resolve_adapter};

/// Counts for the status line, e.g. "Now: GPU (RTX 3060) on 3 of 4 cameras; 1 on CPU: ...".
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DecodeSummary {
    /// Tiles that report a decoder. `0` means "no camera is playing".
    pub playing: usize,
    pub gpu: usize,
    /// Name of the GPU the first tile (in the order given) decodes on.
    pub gpu_adapter: Option<String>,
    /// The chosen GPU was not found and the default one is used.
    pub adapter_fallback: bool,
    pub cpu: usize,
    /// The most common reason among the CPU tiles (the first one wins a tie).
    pub cpu_reason: Option<CpuReason>,
    /// Show the CPU part as a warning: Decoding is set to GPU and a tile still fell back.
    pub warning: bool,
}

/// Sums the decoders of the tiles, in the order given (callers sort for a stable first pick).
pub fn summarize<'a>(
    infos: impl IntoIterator<Item = &'a DecoderInfo>,
    mode: DecodeMode,
) -> DecodeSummary {
    let mut out = DecodeSummary::default();
    let mut reasons: Vec<(CpuReason, usize)> = Vec::new();
    for info in infos {
        out.playing += 1;
        match info {
            DecoderInfo::Gpu {
                adapter,
                adapter_fallback,
            } => {
                out.gpu += 1;
                out.adapter_fallback |= *adapter_fallback;
                out.gpu_adapter.get_or_insert_with(|| adapter.clone());
            }
            DecoderInfo::Cpu(reason) => {
                out.cpu += 1;
                match reasons.iter_mut().find(|(r, _)| r == reason) {
                    Some((_, n)) => *n += 1,
                    None => reasons.push((reason.clone(), 1)),
                }
            }
        }
    }
    let mut best: Option<&(CpuReason, usize)> = None;
    for entry in &reasons {
        if best.is_none_or(|b| entry.1 > b.1) {
            best = Some(entry);
        }
    }
    if let Some((reason, _)) = best {
        out.warning = reason.is_warning(mode) || reasons.iter().any(|(r, _)| r.is_warning(mode));
        out.cpu_reason = Some(reason.clone());
    }
    out
}

/// The saved adapter is set but no enumerated GPU matches it (and some GPU was found, so the
/// list is known). The picker then shows "not found" while decoding uses the default adapter.
pub fn chosen_adapter_missing(adapters: &[GpuAdapter], saved: Option<&str>) -> bool {
    !adapters.is_empty() && matches!(resolve_adapter(adapters, saved), Some((_, true)))
}

#[cfg(test)]
mod tests {
    use camdeck_core::caps::Codec;
    use camdeck_media::path::Profile;

    use super::*;

    fn gpu(name: &str) -> DecoderInfo {
        DecoderInfo::Gpu {
            adapter: name.into(),
            adapter_fallback: false,
        }
    }

    fn adapter(id: &str) -> GpuAdapter {
        GpuAdapter {
            id: id.into(),
            name: format!("GPU {id}"),
            vendor_id: 0x10de,
        }
    }

    #[test]
    fn no_tile_with_a_decoder_means_nobody_is_playing() {
        let s = summarize([], DecodeMode::Auto);
        assert_eq!(s, DecodeSummary::default());
        assert_eq!(s.playing, 0);
    }

    #[test]
    fn all_on_the_gpu_names_the_adapter() {
        let infos = [gpu("RTX 3060"), gpu("RTX 3060")];
        let s = summarize(&infos, DecodeMode::Gpu);
        assert_eq!((s.playing, s.gpu, s.cpu), (2, 2, 0));
        assert_eq!(s.gpu_adapter.as_deref(), Some("RTX 3060"));
        assert!(s.cpu_reason.is_none() && !s.warning);
    }

    #[test]
    fn a_mixed_set_counts_both_and_names_the_common_cpu_reason() {
        let h265 = CpuReason::Unsupported {
            codec: Codec::H265,
            profile: Profile::HevcMain10,
        };
        let infos = [
            gpu("RTX 3060"),
            DecoderInfo::Cpu(CpuReason::NoFirstFrame),
            DecoderInfo::Cpu(h265.clone()),
            DecoderInfo::Cpu(h265.clone()),
        ];
        let s = summarize(&infos, DecodeMode::Gpu);
        assert_eq!((s.playing, s.gpu, s.cpu), (4, 1, 3));
        assert_eq!(s.cpu_reason, Some(h265));
        assert!(s.warning, "GPU mode fell back: a warning");
    }

    #[test]
    fn an_auto_fallback_and_a_cpu_choice_are_not_warnings() {
        let infos = [DecoderInfo::Cpu(CpuReason::NoHardwareGpu)];
        assert!(!summarize(&infos, DecodeMode::Auto).warning);
        let infos = [DecoderInfo::Cpu(CpuReason::ModeCpu)];
        let s = summarize(&infos, DecodeMode::Cpu);
        assert!(!s.warning);
        assert_eq!(s.cpu_reason, Some(CpuReason::ModeCpu));
    }

    #[test]
    fn the_adapter_fallback_flag_is_carried() {
        let infos = [DecoderInfo::Gpu {
            adapter: "Default GPU".into(),
            adapter_fallback: true,
        }];
        assert!(summarize(&infos, DecodeMode::Auto).adapter_fallback);
    }

    #[test]
    fn a_saved_adapter_that_is_gone_is_reported_once_the_list_is_known() {
        let list = [
            adapter("10de-2484-146b1458-a1"),
            adapter("8086-9a49-00000000-01"),
        ];
        assert!(!chosen_adapter_missing(&list, None));
        assert!(!chosen_adapter_missing(
            &list,
            Some("8086-9a49-00000000-01")
        ));
        assert!(chosen_adapter_missing(&list, Some("1002-73bf-00000000-c1")));
        assert!(!chosen_adapter_missing(&[], Some("1002-73bf-00000000-c1")));
    }
}
