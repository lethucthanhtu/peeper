//! The first-build budget (ADR-0073) and the check of one run against it.

use std::time::Duration;

use serde::Serialize;

/// The build should finish within this.
pub const BUILD_TARGET: Duration = Duration::from_secs(30 * 60);
/// The build is stopped at this; the runner's own limit.
pub const HARD_STOP: Duration = camdeck_app::build3d::runner::TIMEOUT;
/// Most CPU time per wall-clock second the helper may use (4 threads plus overhead).
pub const MAX_CPU_PER_WALL: f64 = 4.2;
/// Most memory the helper's Job may commit, MiB; the Job's own cap.
pub const MAX_HELPER_MB: f64 = camdeck_app::build3d::runner::MEMORY_MB as f64;

/// What one run measured.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Measured {
    /// Start of the helper to its end.
    pub wall: Duration,
    /// Helper CPU time (user plus kernel).
    pub cpu: Duration,
    /// Peak memory of the helper's Job, MiB, when it was counted.
    pub peak_mb: Option<f64>,
}

impl Measured {
    /// CPU seconds per wall second; 0 for a zero wall time.
    pub fn cpu_per_wall(&self) -> f64 {
        let wall = self.wall.as_secs_f64();
        if wall > 0.0 {
            self.cpu.as_secs_f64() / wall
        } else {
            0.0
        }
    }
}

/// One target and whether the run met it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Check {
    /// Short name of the target.
    pub name: &'static str,
    /// The measured value (`NaN` when it could not be measured).
    pub measured: f64,
    /// The most the value may be.
    pub limit: f64,
    /// True when `measured <= limit`; an unmeasured value fails.
    pub pass: bool,
}

impl Check {
    fn at_most(name: &'static str, measured: Option<f64>, limit: f64) -> Self {
        Self {
            name,
            measured: measured.unwrap_or(f64::NAN),
            limit,
            pass: measured.is_some_and(|m| m <= limit),
        }
    }
}

/// The run checked against every target.
pub fn check(m: &Measured) -> Vec<Check> {
    vec![
        Check::at_most(
            "build_wall_s",
            Some(m.wall.as_secs_f64()),
            BUILD_TARGET.as_secs_f64(),
        ),
        Check::at_most("cpu_per_wall", Some(m.cpu_per_wall()), MAX_CPU_PER_WALL),
        Check::at_most("helper_peak_mb", m.peak_mb, MAX_HELPER_MB),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn measured(wall_s: u64, cpu_s: u64, peak_mb: Option<f64>) -> Measured {
        Measured {
            wall: Duration::from_secs(wall_s),
            cpu: Duration::from_secs(cpu_s),
            peak_mb,
        }
    }

    #[test]
    fn a_run_within_budget_passes_every_target() {
        let checks = check(&measured(600, 2_400, Some(900.0)));
        assert_eq!(checks.len(), 3);
        assert!(checks.iter().all(|c| c.pass), "{checks:?}");
    }

    #[test]
    fn each_target_fails_on_its_own() {
        let slow = check(&measured(31 * 60, 60, Some(10.0)));
        assert_eq!(fails(&slow), ["build_wall_s"]);
        let busy = check(&measured(100, 430, Some(10.0)));
        assert_eq!(fails(&busy), ["cpu_per_wall"]);
        let big = check(&measured(100, 100, Some(2_049.0)));
        assert_eq!(fails(&big), ["helper_peak_mb"]);
    }

    #[test]
    fn unmeasured_memory_fails() {
        let checks = check(&measured(1, 1, None));
        assert_eq!(fails(&checks), ["helper_peak_mb"]);
        assert!(checks[2].measured.is_nan());
    }

    #[test]
    fn cpu_per_wall_handles_zero_wall() {
        assert_eq!(measured(0, 5, None).cpu_per_wall(), 0.0);
        assert_eq!(measured(10, 25, None).cpu_per_wall(), 2.5);
    }

    #[test]
    fn the_hard_stop_is_an_hour_and_twice_the_target() {
        assert_eq!(HARD_STOP, Duration::from_secs(3600));
        assert_eq!(HARD_STOP, BUILD_TARGET * 2);
    }

    fn fails(checks: &[Check]) -> Vec<&'static str> {
        checks.iter().filter(|c| !c.pass).map(|c| c.name).collect()
    }
}
