//! The budget run as text for people and as JSON for tests.

use serde::Serialize;

use super::run::Run;
use super::stages::Stage;
use super::targets::{self, Check};

/// The whole result of one budget run.
#[derive(Debug, Serialize)]
pub struct Report {
    /// `full` or `ci`.
    pub scale: &'static str,
    /// Cameras in the synthetic site.
    pub cameras: usize,
    /// PTZ cameras among them.
    pub ptz: usize,
    /// `ok`, or why the build failed.
    pub build: String,
    /// Wall time of the build, seconds.
    pub wall_s: f64,
    /// Helper CPU time, seconds.
    pub cpu_s: f64,
    /// CPU seconds per wall second.
    pub cpu_per_wall: f64,
    /// Peak memory of the helper's Job, MiB.
    pub peak_mb: Option<f64>,
    /// The stages the helper ran.
    pub stages: Vec<Stage>,
    /// Every target with its measured value.
    pub checks: Vec<Check>,
    /// The build succeeded, every stage completed and every target was met.
    pub pass: bool,
}

impl Report {
    /// The report of `run` over a site of `cameras` cameras (`ptz` PTZ) at `scale`.
    pub fn new(scale: &'static str, cameras: usize, ptz: usize, run: Run) -> Self {
        let checks = targets::check(&run.measured);
        let pass = run.result.is_ok()
            && !run.stages.is_empty()
            && run.stages.iter().all(|s| s.completed)
            && checks.iter().all(|c| c.pass);
        Self {
            scale,
            cameras,
            ptz,
            build: run.result.map_or_else(|e| e.to_string(), |()| "ok".into()),
            wall_s: run.measured.wall.as_secs_f64(),
            cpu_s: run.measured.cpu.as_secs_f64(),
            cpu_per_wall: run.measured.cpu_per_wall(),
            peak_mb: run.measured.peak_mb,
            stages: run.stages,
            checks,
            pass,
        }
    }

    /// The report as a short table.
    pub fn text(&self) -> String {
        let mut out = format!(
            "map_eval budget ({}): {} cameras, {} PTZ; build {}\n",
            self.scale, self.cameras, self.ptz, self.build
        );
        out += &format!(
            "  wall {:.3} s, cpu {:.3} s, cpu/wall {:.2}\n",
            self.wall_s, self.cpu_s, self.cpu_per_wall
        );
        for s in &self.stages {
            let state = if s.completed { "completed" } else { "started" };
            out += &format!("  stage {:<16} {state}\n", s.name);
        }
        for c in &self.checks {
            let mark = if c.pass { "ok  " } else { "MISS" };
            out += &format!(
                "  {mark} {:<16} {:>10.3} <= {}\n",
                c.name, c.measured, c.limit
            );
        }
        out += if self.pass { "PASS\n" } else { "FAIL\n" };
        out
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use camdeck_app::build3d::Build3dError;

    use super::*;
    use crate::budget::targets::Measured;

    fn run(result: Result<(), Build3dError>, completed: bool) -> Run {
        Run {
            measured: Measured {
                wall: Duration::from_secs(2),
                cpu: Duration::from_secs(3),
                peak_mb: Some(120.0),
            },
            stages: vec![Stage {
                name: "site".into(),
                started: true,
                completed,
            }],
            result,
        }
    }

    #[test]
    fn a_good_build_passes() {
        let report = Report::new("ci", 3, 1, run(Ok(()), true));
        assert!(report.pass);
        assert_eq!(report.build, "ok");
        assert_eq!(report.cpu_per_wall, 1.5);
        let text = report.text();
        assert!(text.contains("stage site"), "{text}");
        assert!(text.ends_with("PASS\n"), "{text}");
    }

    #[test]
    fn a_failed_build_or_unfinished_stage_fails() {
        assert!(!Report::new("ci", 3, 1, run(Err(Build3dError::Timeout), true)).pass);
        assert!(!Report::new("ci", 3, 1, run(Ok(()), false)).pass);
    }

    #[test]
    fn json_has_the_numbers_and_checks() {
        let report = Report::new("full", 8, 4, run(Ok(()), true));
        let json: serde_json::Value =
            serde_json::to_value(&report).expect("serializes");
        assert_eq!(json["cameras"], 8);
        assert_eq!(json["peak_mb"], 120.0);
        assert_eq!(json["checks"].as_array().map(Vec::len), Some(3));
        assert_eq!(json["stages"][0]["completed"], true);
    }
}
