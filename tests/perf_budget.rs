//! Integration test: the first-build budget at CI scale (ADR-0073).
//!
//! Runs `map_eval --budget --scale ci` against the built `peeper-stitch` helper over a small
//! synthetic yard and checks the JSON report: the build succeeds, every stage completes and
//! every target (wall time, CPU/wall ratio, helper peak memory) is met. No camera, network or
//! real capture is involved. The full 8-camera run is `map_eval --budget` (see
//! `docs/map-eval.md`).
#![forbid(unsafe_code)]

mod support;

use std::process::Command;

use serde::Deserialize;

use support::{bin_path, temp_home};

#[derive(Debug, Deserialize)]
struct Report {
    build: String,
    stages: Vec<Stage>,
    checks: Vec<Check>,
    pass: bool,
}

#[derive(Debug, Deserialize)]
struct Stage {
    name: String,
    completed: bool,
}

#[derive(Debug, Deserialize)]
struct Check {
    name: String,
    measured: Option<f64>,
    limit: f64,
    pass: bool,
}

#[test]
fn perf_budget_ci_scale_meets_every_target() {
    let dir = temp_home();
    let json = dir.path().join("budget.json");
    let out = Command::new(bin_path("map_eval"))
        .args(["--budget", "--scale", "ci", "--helper"])
        .arg(bin_path("peeper-stitch"))
        .arg("--json")
        .arg(&json)
        .output()
        .expect("run map_eval");
    let stdout = String::from_utf8_lossy(&out.stdout);
    println!("{stdout}{}", String::from_utf8_lossy(&out.stderr));

    let text = std::fs::read_to_string(&json).expect("budget JSON written");
    let report: Report = serde_json::from_str(&text).expect("parse budget JSON");
    assert_eq!(report.build, "ok", "helper build failed");
    assert!(!report.stages.is_empty(), "no stage reported");
    for s in &report.stages {
        assert!(s.completed, "stage {} did not complete", s.name);
    }
    let names: Vec<&str> = report.checks.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["build_wall_s", "cpu_per_wall", "helper_peak_mb"]);
    for c in &report.checks {
        assert!(
            c.pass,
            "target {} missed: {:?} > {}",
            c.name, c.measured, c.limit
        );
    }
    assert!(report.pass, "report says FAIL");
    assert!(out.status.success(), "map_eval exit {}", out.status);
}
