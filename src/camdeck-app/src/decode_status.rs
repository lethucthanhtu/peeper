//! What is decoding right now, summed over the running tiles (Settings > Decoding status line).
//!
//! Pure: the UI formats the numbers, this only counts. Each tile publishes a
//! [`DecoderInfo`] in its `TileView`; tiles that have not shown a frame yet have none and are
//! not counted.

use camdeck_core::caps::{Codec, DecodeMode};
use camdeck_media::path::{CpuReason, DecoderInfo, GpuAdapter, Profile, resolve_adapter};

use crate::i18n::{self, Key, Lang};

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
                if !adapter.is_empty() {
                    out.gpu_adapter.get_or_insert_with(|| adapter.clone());
                }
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

/// "H.265 Main 10": the codec and profile as a person reads them. A profile that does not
/// belong to the codec (or is unknown) is left out.
fn codec_profile_label(codec: Codec, profile: Profile) -> &'static str {
    match (codec, profile) {
        (Codec::H264, Profile::H264High) => "H.264 High",
        (Codec::H264, _) => "H.264",
        (Codec::H265, Profile::HevcMain) => "H.265 Main",
        (Codec::H265, Profile::HevcMain10) => "H.265 Main 10",
        (Codec::H265, _) => "H.265",
    }
}

/// Why a stream is on the CPU, in `lang` (the English `Display` of [`CpuReason`] is for logs).
/// The raw error text of an open failure is not shown: it is English and not for people.
pub fn cpu_reason_in(lang: Lang, reason: &CpuReason) -> String {
    let key = match reason {
        CpuReason::ModeCpu => Key::DecodeReasonModeCpu,
        CpuReason::EnvOverride => Key::DecodeReasonEnvOverride,
        CpuReason::NoHardwareGpu => Key::DecodeReasonNoHardwareGpu,
        CpuReason::SoftwareAdapter => Key::DecodeReasonSoftwareAdapter,
        CpuReason::Unsupported { codec, profile } => {
            return i18n::tr(lang, Key::DecodeReasonUnsupported)
                .replace("{what}", codec_profile_label(*codec, *profile));
        }
        CpuReason::OpenFailed(_) => Key::DecodeReasonOpenFailed,
        CpuReason::NoFirstFrame => Key::DecodeReasonNoFirstFrame,
        CpuReason::DeviceLost => Key::DecodeReasonDeviceLost,
    };
    i18n::tr(lang, key).to_owned()
}

/// The Settings status line under the Decoding row, in `lang`.
pub fn status_line_in(lang: Lang, s: &DecodeSummary) -> String {
    let tr = |key| i18n::tr(lang, key);
    // An unknown adapter name drops the "(name)" part instead of showing "GPU ()".
    let named = |t: &str| match s.gpu_adapter.as_deref() {
        Some(name) => t.replace("{adapter}", name),
        None => t.replace(" ({adapter})", ""),
    };
    let reason = s
        .cpu_reason
        .as_ref()
        .map(|r| cpu_reason_in(lang, r))
        .unwrap_or_default();
    if s.playing == 0 {
        tr(Key::DecodeNowNone).to_owned()
    } else if s.gpu == 0 {
        tr(Key::DecodeNowCpu).replace("{reason}", &reason)
    } else if s.cpu == 0 && s.gpu == 1 {
        named(tr(Key::DecodeNowGpuOne))
    } else if s.cpu == 0 {
        named(tr(Key::DecodeNowGpuAll)).replace("{n}", &s.gpu.to_string())
    } else {
        named(tr(Key::DecodeNowMixed))
            .replace("{gpu}", &s.gpu.to_string())
            .replace("{total}", &s.playing.to_string())
            .replace("{cpu}", &s.cpu.to_string())
            .replace("{reason}", &reason)
    }
}

/// [`status_line_in`] in the active language.
pub fn status_line(s: &DecodeSummary) -> String {
    status_line_in(i18n::current(), s)
}

/// "Chosen GPU not found, using <name>", in `lang`.
pub fn adapter_missing_in(lang: Lang, default_name: &str) -> String {
    i18n::tr(lang, Key::SettingsDecodeAdapterMissing).replace("{name}", default_name)
}

/// Picker labels for the adapters, in order. Identical names (two of the same card) get a
/// friendly `#1`, `#2` suffix so they can be told apart; a unique name stays as it is.
pub fn adapter_labels(adapters: &[GpuAdapter]) -> Vec<String> {
    adapters
        .iter()
        .enumerate()
        .map(|(i, a)| {
            let same = |b: &&GpuAdapter| b.name == a.name;
            if adapters.iter().filter(same).count() < 2 {
                a.name.clone()
            } else {
                let n = adapters[..=i].iter().filter(same).count();
                format!("{} #{n}", a.name)
            }
        })
        .collect()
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

    fn summary(playing: usize, gpu: usize, reason: Option<CpuReason>) -> DecodeSummary {
        DecodeSummary {
            playing,
            gpu,
            gpu_adapter: (gpu > 0).then(|| "NVIDIA GeForce RTX 3060".to_owned()),
            adapter_fallback: false,
            cpu: playing - gpu,
            cpu_reason: reason,
            warning: false,
        }
    }

    #[test]
    fn the_status_line_names_the_gpu_when_every_camera_uses_it() {
        let all = status_line_in(Lang::En, &summary(4, 4, None));
        assert_eq!(all, "Now: GPU (NVIDIA GeForce RTX 3060) on all 4 cameras");
        let one = status_line_in(Lang::En, &summary(1, 1, None));
        assert_eq!(one, "Now: GPU (NVIDIA GeForce RTX 3060) on 1 camera");
        assert_eq!(
            status_line_in(Lang::Vi, &summary(4, 4, None)),
            "Hiện tại: GPU (NVIDIA GeForce RTX 3060) cho cả 4 camera"
        );
    }

    #[test]
    fn an_unknown_adapter_name_is_left_out_of_the_status_line() {
        let infos = [
            DecoderInfo::Gpu {
                adapter: String::new(),
                adapter_fallback: false,
            },
            DecoderInfo::Gpu {
                adapter: "NVIDIA GeForce RTX 3060".into(),
                adapter_fallback: false,
            },
        ];
        let s = summarize(&infos, DecodeMode::Auto);
        assert_eq!(s.gpu_adapter.as_deref(), Some("NVIDIA GeForce RTX 3060"));
        let unnamed = DecodeSummary {
            gpu_adapter: None,
            ..summary(2, 2, None)
        };
        assert_eq!(
            status_line_in(Lang::En, &unnamed),
            "Now: GPU on all 2 cameras"
        );
        assert_eq!(
            status_line_in(Lang::Vi, &unnamed),
            "Hiện tại: GPU cho cả 2 camera"
        );
    }

    #[test]
    fn the_status_line_counts_a_mixed_set_and_says_why_some_use_the_cpu() {
        let h265 = CpuReason::Unsupported {
            codec: Codec::H265,
            profile: Profile::HevcMain10,
        };
        let s = summary(4, 3, Some(h265));
        assert_eq!(
            status_line_in(Lang::En, &s),
            "Now: GPU (NVIDIA GeForce RTX 3060) on 3 of 4 cameras; 1 on CPU: \
             H.265 Main 10 not supported by this GPU"
        );
        assert_eq!(
            status_line_in(Lang::Vi, &s),
            "Hiện tại: GPU (NVIDIA GeForce RTX 3060) cho 3/4 camera; 1 camera dùng CPU: \
             GPU này không hỗ trợ H.265 Main 10"
        );
    }

    #[test]
    fn the_status_line_for_an_all_cpu_set_gives_the_reason() {
        let s = summary(2, 0, Some(CpuReason::ModeCpu));
        assert_eq!(
            status_line_in(Lang::En, &s),
            "Now: CPU (Decoding is set to CPU)"
        );
        assert_eq!(
            status_line_in(Lang::Vi, &s),
            "Hiện tại: CPU (Giải mã đang đặt là CPU)"
        );
    }

    #[test]
    fn the_status_line_says_when_no_camera_is_playing() {
        let s = DecodeSummary::default();
        assert_eq!(status_line_in(Lang::En, &s), "Now: no camera is playing");
        assert_eq!(
            status_line_in(Lang::Vi, &s),
            "Hiện tại: chưa có camera nào đang phát"
        );
    }

    #[test]
    fn every_cpu_reason_has_its_own_plain_text_in_both_languages() {
        let reasons = [
            CpuReason::ModeCpu,
            CpuReason::EnvOverride,
            CpuReason::NoHardwareGpu,
            CpuReason::SoftwareAdapter,
            CpuReason::Unsupported {
                codec: Codec::H264,
                profile: Profile::H264High,
            },
            CpuReason::OpenFailed("E_FAIL 0x80004005".into()),
            CpuReason::NoFirstFrame,
            CpuReason::DeviceLost,
        ];
        for lang in [Lang::En, Lang::Vi] {
            let texts: Vec<String> = reasons.iter().map(|r| cpu_reason_in(lang, r)).collect();
            let mut unique = texts.clone();
            unique.sort();
            unique.dedup();
            assert_eq!(
                unique.len(),
                reasons.len(),
                "{lang:?} texts collide: {texts:?}"
            );
            for t in &texts {
                assert!(!t.contains('{'), "{lang:?}: placeholder left in {t:?}");
                assert!(
                    !t.contains("0x80004005"),
                    "{lang:?}: raw error leaked: {t:?}"
                );
            }
        }
    }

    #[test]
    fn the_codec_and_profile_read_like_the_stream_labels() {
        let label =
            |codec, profile| cpu_reason_in(Lang::En, &CpuReason::Unsupported { codec, profile });
        assert_eq!(
            label(Codec::H264, Profile::H264High),
            "H.264 High not supported by this GPU"
        );
        assert_eq!(
            label(Codec::H265, Profile::HevcMain),
            "H.265 Main not supported by this GPU"
        );
        assert_eq!(
            label(Codec::H265, Profile::Other),
            "H.265 not supported by this GPU"
        );
        assert_eq!(
            label(Codec::H264, Profile::HevcMain10),
            "H.264 not supported by this GPU"
        );
    }

    #[test]
    fn the_missing_adapter_line_names_the_gpu_in_use() {
        assert_eq!(
            adapter_missing_in(Lang::En, "Intel UHD"),
            "Chosen GPU not found, using Intel UHD"
        );
        assert_eq!(
            adapter_missing_in(Lang::Vi, "Intel UHD"),
            "Không tìm thấy GPU đã chọn, đang dùng Intel UHD"
        );
    }

    #[test]
    fn identical_adapter_names_get_a_hash_number_and_unique_ones_do_not() {
        let named = |id: &str, name: &str| GpuAdapter {
            id: id.into(),
            name: name.into(),
            vendor_id: 0x10de,
        };
        let list = [
            named("a", "NVIDIA GeForce RTX 3060"),
            named("b", "Intel(R) UHD Graphics"),
            named("c", "NVIDIA GeForce RTX 3060"),
        ];
        assert_eq!(
            adapter_labels(&list),
            [
                "NVIDIA GeForce RTX 3060 #1",
                "Intel(R) UHD Graphics",
                "NVIDIA GeForce RTX 3060 #2"
            ]
        );
        assert_eq!(
            adapter_labels(&list[..2]),
            ["NVIDIA GeForce RTX 3060", "Intel(R) UHD Graphics"]
        );
        assert!(adapter_labels(&[]).is_empty());
    }
}
