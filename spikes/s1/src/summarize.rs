//! Groups run reports per configuration, excludes unusable runs and applies the verdict.
use crate::decode::DecodePath;
use crate::report::RunReport;
use crate::verdict::{Verdict, verdict};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ConfigKey {
    pub decode: String,
    pub codec: String,
    pub knob_level: u8,
}

#[derive(Clone, Debug)]
pub struct ConfigSummary {
    pub key: ConfigKey,
    pub runs: usize,
    /// (label, reason)
    pub excluded: Vec<(String, String)>,
    pub median_private_ws_mb: Option<f64>,
    pub median_cpu_pct: Option<f64>,
    pub median_copy_cpu_pct: Option<f64>,
    pub median_gpu_local_mb: Option<f64>,
    pub median_latency_p50_ms: Option<f64>,
    pub median_latency_p95_ms: Option<f64>,
    pub median_time_to_first_window_ms: Option<f64>,
    pub median_time_to_live_ms: Option<f64>,
}

#[derive(Clone, Debug)]
pub struct Summary {
    pub configs: Vec<ConfigSummary>,
    /// The worst hw codec at the highest measured knob level.
    pub gate: Option<(ConfigKey, Verdict)>,
}

const MAX_GROWTH_MB: f64 = 2.0;
const MIN_FPS: f64 = 13.5;

/// Why a run must not count towards a median, or `None` when it is usable.
pub fn exclusion_reason(r: &RunReport) -> Option<String> {
    if let Some(e) = &r.error {
        return Some(format!("run error: {e}"));
    }
    if r.private_ws_mb_at_60s.is_none() {
        return Some("no private working set at 60 s (run shorter than 60 s after live)".into());
    }
    if r.decode_requested == "hw"
        && let Some((i, t)) = r
            .tiles
            .iter()
            .enumerate()
            .find(|(_, t)| t.decode_used != Some(DecodePath::D3d11va))
    {
        return Some(format!(
            "hw run but tile {} decoded on {:?}",
            i + 1,
            t.decode_used
        ));
    }
    if let Some(g) = r.private_ws_growth_mb_30_60
        && g > MAX_GROWTH_MB
    {
        return Some(format!(
            "unsteady: private working set grew {g:.2} MB from 30 s to 60 s"
        ));
    }
    if let Some((i, t)) = r
        .tiles
        .iter()
        .enumerate()
        .find(|(_, t)| t.fps_live < MIN_FPS)
    {
        return Some(format!(
            "tile {} presented {:.2} fps (< {MIN_FPS})",
            i + 1,
            t.fps_live
        ));
    }
    None
}

fn key_of(r: &RunReport) -> ConfigKey {
    ConfigKey {
        decode: r.decode_requested.clone(),
        codec: r
            .tiles
            .iter()
            .find_map(|t| t.codec.clone())
            .unwrap_or_else(|| "?".into()),
        knob_level: r.knobs.level,
    }
}

fn median(mut v: Vec<f64>) -> Option<f64> {
    v.retain(|x| x.is_finite());
    if v.is_empty() {
        return None;
    }
    v.sort_by(f64::total_cmp);
    let n = v.len();
    Some(if n % 2 == 1 {
        v[n / 2]
    } else {
        (v[n / 2 - 1] + v[n / 2]) / 2.0
    })
}

fn median_of(runs: &[&RunReport], f: impl Fn(&RunReport) -> Option<f64>) -> Option<f64> {
    median(runs.iter().filter_map(|r| f(r)).collect())
}

pub fn summarize(reports: &[RunReport]) -> Summary {
    let mut groups: BTreeMap<ConfigKey, Vec<&RunReport>> = BTreeMap::new();
    for r in reports {
        groups.entry(key_of(r)).or_default().push(r);
    }
    let configs: Vec<ConfigSummary> = groups
        .into_iter()
        .map(|(key, rs)| {
            let mut excluded = Vec::new();
            let mut counted = Vec::new();
            for r in rs {
                match exclusion_reason(r) {
                    Some(why) => excluded.push((r.label.clone(), why)),
                    None => counted.push(r),
                }
            }
            ConfigSummary {
                key,
                runs: counted.len(),
                excluded,
                median_private_ws_mb: median_of(&counted, |r| r.private_ws_mb_at_60s),
                median_cpu_pct: median_of(&counted, |r| r.cpu_pct_30_60),
                median_copy_cpu_pct: median_of(&counted, |r| r.copy_cpu_pct),
                median_gpu_local_mb: median_of(&counted, |r| r.gpu_local_mb_at_60s),
                median_latency_p50_ms: median_of(&counted, |r| r.latency_present_ms.p50),
                median_latency_p95_ms: median_of(&counted, |r| r.latency_present_ms.p95),
                median_time_to_first_window_ms: median_of(&counted, |r| {
                    Some(r.time_to_first_window_ms as f64)
                }),
                median_time_to_live_ms: median_of(&counted, |r| {
                    r.time_to_live_ms.map(|v| v as f64)
                }),
            }
        })
        .collect();
    let gate = gate_of(&configs);
    Summary { configs, gate }
}

/// Worst hw codec (larger median private working set) at the highest knob level with data.
fn gate_of(configs: &[ConfigSummary]) -> Option<(ConfigKey, Verdict)> {
    let hw: Vec<&ConfigSummary> = configs
        .iter()
        .filter(|c| c.key.decode == "hw" && c.median_private_ws_mb.is_some())
        .collect();
    let level = hw.iter().map(|c| c.key.knob_level).max()?;
    let worst = hw
        .into_iter()
        .filter(|c| c.key.knob_level == level)
        .max_by(|a, b| {
            a.median_private_ws_mb
                .unwrap()
                .total_cmp(&b.median_private_ws_mb.unwrap())
        })?;
    let v = verdict(
        worst.median_private_ws_mb.unwrap(),
        level,
        worst.median_copy_cpu_pct.unwrap_or(0.0),
    );
    Some((worst.key.clone(), v))
}

fn cell(v: Option<f64>, digits: usize) -> String {
    v.map_or_else(|| "–".into(), |x| format!("{x:.digits$}"))
}

pub fn render_markdown(s: &Summary) -> String {
    let mut md = String::from(
        "| decode | codec | knob | runs | private WS MB (60 s) | CPU % (30–60 s) | copy CPU % | GPU local MB | present p50 ms | present p95 ms | first window ms | live ms |\n\
         |---|---|---|---|---|---|---|---|---|---|---|---|\n",
    );
    for c in &s.configs {
        md += &format!(
            "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |\n",
            c.key.decode,
            c.key.codec,
            c.key.knob_level,
            c.runs,
            cell(c.median_private_ws_mb, 1),
            cell(c.median_cpu_pct, 2),
            cell(c.median_copy_cpu_pct, 2),
            cell(c.median_gpu_local_mb, 0),
            cell(c.median_latency_p50_ms, 1),
            cell(c.median_latency_p95_ms, 1),
            cell(c.median_time_to_first_window_ms, 0),
            cell(c.median_time_to_live_ms, 0),
        );
    }
    let excluded: Vec<_> = s.configs.iter().flat_map(|c| &c.excluded).collect();
    md += "\nExcluded runs:\n";
    if excluded.is_empty() {
        md += "- none\n";
    }
    for (label, why) in excluded {
        md += &format!("- `{label}`: {why}\n");
    }
    md += "\n";
    md += &match &s.gate {
        Some((k, v)) => format!(
            "Gate (worst hw codec at the highest knob level): {} {} k{} → **{v:?}**\n",
            k.decode, k.codec, k.knob_level
        ),
        None => "Gate: no usable hw runs\n".into(),
    };
    md
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::{DecodePath, Knobs};
    use crate::report::tests::{report, tile};

    fn run(decode: &str, codec: &str, level: u8, mb: f64) -> RunReport {
        let mut t = tile("rtsp://127.0.0.1:8554/s1".into());
        t.codec = Some(codec.into());
        t.decode_used = Some(if decode == "hw" {
            DecodePath::D3d11va
        } else {
            DecodePath::Cpu
        });
        let mut r = report(vec![t.clone(), t]);
        r.decode_requested = decode.into();
        r.knobs = Knobs::for_level(level, 2).unwrap();
        r.private_ws_mb_at_60s = Some(mb);
        r.copy_cpu_pct = Some(0.5);
        r
    }

    #[test]
    fn hw_run_with_cpu_tile_is_excluded() {
        let mut bad = run("hw", "h265", 0, 10.0);
        bad.tiles[1].decode_used = Some(DecodePath::Cpu);
        assert!(exclusion_reason(&bad).is_some());
        let s = summarize(&[bad, run("hw", "h265", 0, 70.0)]);
        let c = &s.configs[0];
        assert_eq!((c.runs, c.excluded.len()), (1, 1));
        assert_eq!(c.median_private_ws_mb, Some(70.0));
    }

    #[test]
    fn growing_run_is_flagged_unsteady() {
        let mut r = run("hw", "h264", 0, 60.0);
        r.private_ws_growth_mb_30_60 = Some(2.5);
        assert!(exclusion_reason(&r).unwrap().contains("unsteady"));
    }

    #[test]
    fn median_of_three() {
        let rs: Vec<_> = [70.0, 60.0, 64.0]
            .iter()
            .map(|&mb| run("hw", "h264", 0, mb))
            .collect();
        assert_eq!(summarize(&rs).configs[0].median_private_ws_mb, Some(64.0));
    }

    #[test]
    fn gate_uses_worst_codec_at_highest_level() {
        let mut rs = vec![
            run("hw", "h264", 0, 60.0),
            run("hw", "h265", 0, 70.0),
            run("cpu", "h265", 0, 90.0),
        ];
        let (k, v) = summarize(&rs).gate.unwrap();
        assert_eq!(
            (k.codec.as_str(), k.knob_level, v),
            ("h265", 0, Verdict::GoWithKnobs)
        );
        rs.push(run("hw", "h265", 1, 64.0));
        let (k, v) = summarize(&rs).gate.unwrap();
        assert_eq!(
            (k.codec.as_str(), k.knob_level, v),
            ("h265", 1, Verdict::Go)
        );
    }

    #[test]
    fn render_contains_verdict() {
        let md = render_markdown(&summarize(&[run("hw", "h265", 0, 70.0)]));
        assert!(md.contains("| hw | h265 |"), "{md}");
        assert!(md.contains("GoWithKnobs"), "{md}");
    }
}
