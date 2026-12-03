//! Owner: T24. --perf-report measurements.
//!
//! [`start`] wraps the app. It stamps the first presented frame against the process
//! creation time, samples the private working set and the tiles' decode paths after
//! [`SAMPLE_AFTER`], writes a small JSON report and closes the window.
#![allow(unsafe_code)] // GetProcessTimes / GetProcessMemoryInfo; see `win`.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use camdeck_media::path::DecodePath;
use eframe::egui;
use serde::Serialize;

use crate::app::CamDeckApp;

/// How long the app runs before the report is written.
pub const SAMPLE_AFTER: Duration = Duration::from_secs(60);

/// Seconds between 1601-01-01 (FILETIME epoch) and 1970-01-01 (Unix epoch).
const FILETIME_UNIX_OFFSET_SECS: u64 = 11_644_473_600;

/// The JSON written to the `--perf-report` file.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Report {
    /// Process creation to the first presented frame.
    pub first_present_ms: f64,
    /// Private working set after [`SAMPLE_AFTER`], in MiB.
    pub private_ws_mb_60s: f64,
    /// Distinct decode paths in use when sampled ("hw", "cpu"), sorted.
    pub decode_paths: Vec<String>,
    /// Number of running tiles when sampled.
    pub tiles: u64,
}

impl Report {
    #[allow(
        clippy::expect_used,
        reason = "the report holds only numbers and strings"
    )]
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("report serializes")
    }
}

/// Short label for a decode path.
pub fn path_label(p: DecodePath) -> &'static str {
    match p {
        DecodePath::Hw => "hw",
        DecodePath::Cpu => "cpu",
    }
}

/// Sorted, de-duplicated labels of the decode paths that are known.
pub fn decode_paths(paths: impl IntoIterator<Item = Option<DecodePath>>) -> Vec<String> {
    let mut out: Vec<String> = paths
        .into_iter()
        .flatten()
        .map(|p| path_label(p).to_owned())
        .collect();
    out.sort();
    out.dedup();
    out
}

/// Milliseconds between two FILETIME stamps (100 ns units); 0 if `later` is earlier.
pub fn filetime_delta_ms(earlier: u64, later: u64) -> f64 {
    later.saturating_sub(earlier) as f64 / 10_000.0
}

/// Bytes to MiB.
pub fn bytes_to_mb(bytes: u64) -> f64 {
    bytes as f64 / (1024.0 * 1024.0)
}

/// A [`SystemTime`] as a FILETIME value (100 ns units since 1601-01-01).
pub fn system_time_to_filetime(t: SystemTime) -> u64 {
    let d = t.duration_since(UNIX_EPOCH).unwrap_or_default();
    (d.as_secs() + FILETIME_UNIX_OFFSET_SECS) * 10_000_000 + u64::from(d.subsec_nanos()) / 100
}

/// Writes the report atomically enough for a test reader: temp file, then rename.
pub fn write_report(path: &Path, report: &Report) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, report.to_json())?;
    std::fs::rename(&tmp, path)
}

/// Wraps `app` so it measures itself and writes `path` after [`SAMPLE_AFTER`].
pub fn start(path: PathBuf, app: CamDeckApp) -> PerfApp {
    tracing::info!(path = %path.display(), "perf report enabled");
    PerfApp {
        inner: app,
        path,
        started: Instant::now(),
        frames: 0,
        first_present_ms: None,
        written: false,
    }
}

pub struct PerfApp {
    inner: CamDeckApp,
    path: PathBuf,
    started: Instant,
    frames: u64,
    first_present_ms: Option<f64>,
    written: bool,
}

impl PerfApp {
    fn sample(&self) -> Report {
        let views: Vec<Option<DecodePath>> = self
            .inner
            .rt
            .tiles
            .handles
            .values()
            .map(|h| h.state().borrow().path)
            .collect();
        Report {
            first_present_ms: self.first_present_ms.unwrap_or(f64::NAN),
            private_ws_mb_60s: win::private_working_set()
                .map(bytes_to_mb)
                .unwrap_or(f64::NAN),
            tiles: views.len() as u64,
            decode_paths: decode_paths(views),
        }
    }
}

impl eframe::App for PerfApp {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        // eframe presents after `ui` returns, so the start of the second call is the
        // first moment the first frame is known to be on screen.
        self.frames += 1;
        if self.frames == 2 && self.first_present_ms.is_none() {
            let now = system_time_to_filetime(SystemTime::now());
            self.first_present_ms = win::process_creation().map(|c| filetime_delta_ms(c, now));
            tracing::info!(ms = ?self.first_present_ms, "first frame presented");
        }
        self.inner.ui(ui, frame);
        if self.written {
            return;
        }
        if self.started.elapsed() >= SAMPLE_AFTER {
            let report = self.sample();
            match write_report(&self.path, &report) {
                Ok(()) => tracing::info!(?report, "perf report written"),
                Err(e) => tracing::error!(error = %e, "perf report could not be written"),
            }
            self.written = true;
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        } else {
            ui.ctx().request_repaint_after(Duration::from_millis(500));
        }
    }

    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        self.inner.on_exit(gl);
    }
}

pub(crate) mod win {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX2,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

    /// Creation time of this process as FILETIME (100 ns units since 1601).
    pub fn process_creation() -> Option<u64> {
        let (mut created, mut exited, mut kernel, mut user) = Default::default();
        // SAFETY: the pseudo-handle is always valid for this process; all four pointers
        // reference live, writable FILETIME locals.
        unsafe {
            GetProcessTimes(
                GetCurrentProcess(),
                &mut created,
                &mut exited,
                &mut kernel,
                &mut user,
            )
        }
        .ok()?;
        let created: FILETIME = created;
        Some((u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime))
    }

    /// Private working set of this process in bytes.
    pub fn private_working_set() -> Option<u64> {
        let mut c = PROCESS_MEMORY_COUNTERS_EX2 {
            cb: size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32,
            ..Default::default()
        };
        // SAFETY: `c` is a live, correctly sized EX2 struct and `cb` says so; the API
        // accepts the extended struct through the base pointer type.
        unsafe {
            GetProcessMemoryInfo(
                GetCurrentProcess(),
                (&raw mut c).cast::<PROCESS_MEMORY_COUNTERS>(),
                c.cb,
            )
        }
        .ok()?;
        Some(c.PrivateWorkingSetSize as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_json_has_the_documented_fields() {
        let r = Report {
            first_present_ms: 412.5,
            private_ws_mb_60s: 97.25,
            decode_paths: vec!["hw".into()],
            tiles: 2,
        };
        let v: serde_json::Value = serde_json::from_str(&r.to_json()).unwrap();
        assert_eq!(v["first_present_ms"], 412.5);
        assert_eq!(v["private_ws_mb_60s"], 97.25);
        assert_eq!(v["decode_paths"], serde_json::json!(["hw"]));
        assert_eq!(v["tiles"], 2);
        assert_eq!(v.as_object().unwrap().len(), 4);
    }

    #[test]
    fn decode_paths_are_sorted_unique_and_skip_unknown() {
        let got = decode_paths([
            Some(DecodePath::Hw),
            None,
            Some(DecodePath::Cpu),
            Some(DecodePath::Hw),
        ]);
        assert_eq!(got, vec!["cpu".to_owned(), "hw".to_owned()]);
        assert!(decode_paths([None, None]).is_empty());
    }

    #[test]
    fn filetime_conversion_and_delta() {
        assert_eq!(system_time_to_filetime(UNIX_EPOCH), 116_444_736_000_000_000);
        let t = UNIX_EPOCH + Duration::from_millis(1_500);
        assert_eq!(
            filetime_delta_ms(
                system_time_to_filetime(UNIX_EPOCH),
                system_time_to_filetime(t)
            ),
            1_500.0
        );
        assert_eq!(filetime_delta_ms(10, 5), 0.0);
    }

    #[test]
    fn bytes_convert_to_mib() {
        assert_eq!(bytes_to_mb(120 * 1024 * 1024), 120.0);
    }

    #[test]
    fn live_process_probes_return_plausible_values() {
        let created = win::process_creation().expect("creation time");
        let now = system_time_to_filetime(SystemTime::now());
        assert!(created <= now);
        let ws = win::private_working_set().expect("working set");
        assert!(ws > 0);
    }

    #[test]
    fn write_report_creates_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("perf.json");
        let r = Report {
            first_present_ms: 1.0,
            private_ws_mb_60s: 2.0,
            decode_paths: vec![],
            tiles: 0,
        };
        write_report(&path, &r).unwrap();
        let back: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(back["tiles"], 0);
        assert!(!path.with_extension("tmp").exists());
    }
}
