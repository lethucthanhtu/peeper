//! The per-run JSON report. Sources are always stored redacted (`SourceSpec::redacted`).
use crate::decode::d3d11::AdapterInfo;
use crate::decode::{DecodePath, Knobs};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const SCHEMA: u32 = 1;

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct RunReport {
    pub schema: u32,
    pub label: String,
    /// "hw" | "cpu"
    pub decode_requested: String,
    pub knobs: Knobs,
    pub adapter: Option<AdapterInfo>,
    pub logical_cores: u32,
    pub tiles: Vec<TileReport>,
    pub samples: Vec<Sample>,
    pub time_to_first_window_ms: u64,
    pub time_to_live_ms: Option<u64>,
    pub private_ws_mb_at_60s: Option<f64>,
    pub private_ws_growth_mb_30_60: Option<f64>,
    pub peak_private_ws_mb: f64,
    pub cpu_pct_30_60: Option<f64>,
    pub copy_cpu_pct: Option<f64>,
    pub copy_core_pct: Option<f64>,
    pub gpu_local_mb_at_60s: Option<f64>,
    pub latency_present_ms: LatencyMs,
    pub latency_decode_ms: LatencyMs,
    pub error: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct TileReport {
    pub source: String,
    pub codec: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub decode_used: Option<DecodePath>,
    pub time_to_first_frame_ms: Option<u64>,
    pub frames_presented: u64,
    pub frames_decoded: u64,
    pub frames_dropped_slot: u64,
    pub frames_dropped_nobuf: u64,
    pub aus_skipped: u64,
    pub decode_errors: u64,
    pub fps_live: f64,
    pub error: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug)]
pub struct Sample {
    pub t_live_s: f64,
    pub private_ws_mb: f64,
    pub working_set_mb: f64,
    pub cpu_pct: f64,
    pub gpu_local_mb: Option<f64>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default)]
pub struct LatencyMs {
    pub p50: Option<f64>,
    pub p95: Option<f64>,
    pub p99: Option<f64>,
    pub max: Option<f64>,
}

impl LatencyMs {
    pub fn from_hist(h: &crate::metrics::LatencyHist) -> LatencyMs {
        LatencyMs {
            p50: h.percentile_ms(50.0),
            p95: h.percentile_ms(95.0),
            p99: h.percentile_ms(99.0),
            max: h.max_ms(),
        }
    }
}

/// The sample whose `t_live_s` is nearest to `t`, if any sample lies within 1.5 s of it.
pub fn sample_near(samples: &[Sample], t: f64) -> Option<Sample> {
    samples
        .iter()
        .copied()
        .filter(|s| (s.t_live_s - t).abs() <= 1.5)
        .min_by(|a, b| (a.t_live_s - t).abs().total_cmp(&(b.t_live_s - t).abs()))
}

impl RunReport {
    pub fn write_json(&self, path: &Path) -> Result<()> {
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
        }
        let json = serde_json::to_vec_pretty(self)?;
        std::fs::write(path, json).with_context(|| format!("write {}", path.display()))
    }

    pub fn read_json(path: &Path) -> Result<RunReport> {
        let bytes = std::fs::read(path).with_context(|| format!("read {}", path.display()))?;
        serde_json::from_slice(&bytes).with_context(|| format!("parse {}", path.display()))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::source::SourceSpec;

    pub(crate) fn tile(source: String) -> TileReport {
        TileReport {
            source,
            codec: Some("h265".into()),
            width: Some(1920),
            height: Some(1080),
            decode_used: Some(DecodePath::D3d11va),
            time_to_first_frame_ms: Some(412),
            frames_presented: 1100,
            frames_decoded: 1125,
            frames_dropped_slot: 25,
            frames_dropped_nobuf: 0,
            aus_skipped: 3,
            decode_errors: 0,
            fps_live: 15.0,
            error: None,
        }
    }

    pub(crate) fn report(tiles: Vec<TileReport>) -> RunReport {
        RunReport {
            schema: SCHEMA,
            label: "unit".into(),
            decode_requested: "hw".into(),
            knobs: Knobs::for_level(0, 2).unwrap(),
            adapter: None,
            logical_cores: 16,
            tiles,
            samples: vec![Sample {
                t_live_s: 60.0,
                private_ws_mb: 98.5,
                working_set_mb: 160.0,
                cpu_pct: 3.2,
                gpu_local_mb: Some(310.0),
            }],
            time_to_first_window_ms: 180,
            time_to_live_ms: Some(900),
            private_ws_mb_at_60s: Some(98.5),
            private_ws_growth_mb_30_60: Some(0.4),
            peak_private_ws_mb: 101.0,
            cpu_pct_30_60: Some(3.1),
            copy_cpu_pct: Some(0.2),
            copy_core_pct: Some(3.2),
            gpu_local_mb_at_60s: Some(310.0),
            latency_present_ms: LatencyMs {
                p50: Some(20.0),
                p95: Some(35.0),
                p99: Some(50.0),
                max: Some(80.0),
            },
            latency_decode_ms: LatencyMs::default(),
            error: None,
        }
    }

    #[test]
    fn roundtrip_json() {
        let dir = tempfile::Builder::new()
            .prefix("report-")
            .tempdir_in(crate::datadir::s1_dir().unwrap().join("tmp"))
            .unwrap();
        let r = report(vec![tile("rtsp://127.0.0.1:8554/s1-h265".into())]);
        let path = dir.path().join("r.json");
        r.write_json(&path).unwrap();
        let back = RunReport::read_json(&path).unwrap();
        assert_eq!(
            serde_json::to_value(&r).unwrap(),
            serde_json::to_value(&back).unwrap()
        );
    }

    /// Review Focus 4.
    #[test]
    fn report_json_has_no_password_or_camera_host() {
        let spec = SourceSpec::parse(
            "rtsp://192.168.1.20:554/Streaming/Channels/101",
            Some("admin".into()),
            Some("s1-sentinel-secret".into()),
        )
        .unwrap();
        let mut t = tile(spec.redacted(1));
        t.error = Some(spec.scrub("connect to 192.168.1.20 failed (s1-sentinel-secret)"));
        let json = serde_json::to_string(&report(vec![t])).unwrap();
        assert!(!json.contains("s1-sentinel-secret"), "{json}");
        assert!(!json.contains("192.168.1.20"), "{json}");
    }

    #[test]
    fn sample_near_picks_closest_within_tolerance() {
        let s = |t| Sample {
            t_live_s: t,
            private_ws_mb: t,
            working_set_mb: 0.0,
            cpu_pct: 0.0,
            gpu_local_mb: None,
        };
        let v = [s(58.9), s(59.9), s(61.0)];
        assert_eq!(sample_near(&v, 60.0).unwrap().t_live_s, 59.9);
        assert!(sample_near(&v, 30.0).is_none());
    }
}
