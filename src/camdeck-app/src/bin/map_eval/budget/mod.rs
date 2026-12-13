//! First-build budget evaluation (ADR-0073, plan P0.7).
//!
//! `map_eval --budget` builds a synthetic site with the real helper, through the app's own
//! build runner, and checks wall time, CPU time per wall second and the helper's peak memory
//! against [`targets`]. `map_eval --burn` is a synthetic helper-like CPU load for perf tests.

pub mod burn;
pub mod launcher;
pub mod report;
pub mod run;
pub mod site;
pub mod stages;
pub mod targets;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use camdeck_app::build3d::gate::FULL_THREADS;
use camdeck_app::build3d::runner::HELPER;

use report::Report;

/// Seed of the synthetic site; fixed so runs compare.
const SEED: u64 = 1;

/// How big the synthetic site is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scale {
    /// The plan's site: 8 cameras, 4 of them PTZ.
    Full,
    /// A small site for CI: 3 cameras, 1 PTZ.
    Ci,
}

impl Scale {
    /// The scale named `name` (`full` or `ci`).
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "full" => Some(Self::Full),
            "ci" => Some(Self::Ci),
            _ => None,
        }
    }

    /// The scale's name.
    pub fn name(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Ci => "ci",
        }
    }

    /// Cameras and PTZ cameras in the site.
    pub fn cameras(self) -> (usize, usize) {
        match self {
            Self::Full => (8, 4),
            Self::Ci => (3, 1),
        }
    }
}

/// Runs `--budget`: exit 0 when every target is met, 1 when one is missed, 2 on an error.
pub fn main(scale: Scale, helper: Option<PathBuf>, json: Option<&Path>) -> ExitCode {
    let helper = match helper.map_or_else(beside_me, Ok) {
        Ok(path) => path,
        Err(e) => {
            eprintln!("map_eval: cannot find the helper: {e}");
            return ExitCode::from(2);
        }
    };
    let (cameras, ptz) = scale.cameras();
    let run = match run::run(&helper, &std::env::temp_dir(), SEED, cameras, ptz) {
        Ok(run) => run,
        Err(e) => {
            eprintln!("map_eval: {e}");
            return ExitCode::from(2);
        }
    };
    let report = Report::new(scale.name(), cameras, ptz, run);
    print!("{}", report.text());
    if let Some(path) = json {
        let written = serde_json::to_vec_pretty(&report)
            .map_err(std::io::Error::other)
            .and_then(|bytes| std::fs::write(path, bytes));
        if let Err(e) = written {
            eprintln!("map_eval: cannot write {}: {e}", path.display());
            return ExitCode::from(2);
        }
    }
    if report.pass {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// Runs `--burn`: a synthetic load of `threads` (default the build's) for `secs` seconds.
pub fn main_burn(secs: u64, threads: Option<u32>) -> ExitCode {
    let threads = threads.unwrap_or(FULL_THREADS);
    println!("map_eval burn (synthetic load): {threads} threads for {secs} s");
    burn::burn(Duration::from_secs(secs), threads);
    ExitCode::SUCCESS
}

/// The helper beside this executable.
fn beside_me() -> std::io::Result<PathBuf> {
    Ok(std::env::current_exe()?.with_file_name(HELPER))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scales_round_trip_by_name() {
        for scale in [Scale::Full, Scale::Ci] {
            assert_eq!(Scale::parse(scale.name()), Some(scale));
        }
        assert_eq!(Scale::parse("huge"), None);
        assert_eq!(Scale::Full.cameras(), (8, 4));
    }
}
