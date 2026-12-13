//! One budget run: a synthetic site in a throw-away data folder, built by the real helper
//! through the app's own runner, with wall time, CPU time, peak memory and stages measured.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use camdeck_app::build3d::gate::FULL_THREADS;
use camdeck_app::build3d::install::site_path;
use camdeck_app::build3d::runner::build_job;
use camdeck_app::build3d::{Build3dError, FsSiteInstall, HelperLauncher, Profile, work_dir};
use camdeck_pano::protocol::build3d::{CHECKPOINT_DIR, Resolution};

use super::launcher::ClockedLauncher;
use super::site::synthetic_site;
use super::stages::{self, Stage};
use super::targets::{HARD_STOP, Measured};

/// Bytes in one MiB.
const MIB: f64 = 1024.0 * 1024.0;

/// What one budget run found.
#[derive(Debug)]
pub struct Run {
    /// The measured numbers.
    pub measured: Measured,
    /// The stages, as the helper left them.
    pub stages: Vec<Stage>,
    /// How the build ended.
    pub result: Result<(), Build3dError>,
}

/// A budget run that could not be set up.
#[derive(Debug, thiserror::Error)]
pub enum RunError {
    /// The data folder or the site file could not be written, or no runtime started.
    #[error("cannot set up the run: {0}")]
    Io(#[from] std::io::Error),
    /// The synthetic site did not encode.
    #[error("cannot encode the synthetic site: {0}")]
    Site(#[from] camdeck_sitemap::model::FileError),
}

/// Builds a synthetic site of `cameras` cameras (`ptz` of them PTZ) from `seed` with the
/// helper at `helper`, in a fresh data folder under `scratch` that is removed afterwards.
pub fn run(
    helper: &Path,
    scratch: &Path,
    seed: u64,
    cameras: usize,
    ptz: usize,
) -> Result<Run, RunError> {
    let data = Scratch::create(scratch.join(format!("map_eval-budget-{}", std::process::id())))?;
    let site = site_path(&data.0);
    if let Some(dir) = site.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(&site, synthetic_site(seed, cameras, ptz).to_bytes()?)?;

    let profile = Profile {
        threads: FULL_THREADS,
        resolution: Resolution::Full,
    };
    let job = build_job(&data.0, &profile);
    let launcher = ClockedLauncher::new(HelperLauncher::at(helper.to_path_buf(), data.0.clone()));
    let installer = FsSiteInstall::new(&data.0);
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    let mut reported: Vec<String> = Vec::new();
    let start = Instant::now();
    let outcome = runtime.block_on(camdeck_app::build3d::run_with_timeout(
        &launcher,
        &job,
        &installer,
        HARD_STOP,
        |p| {
            if !reported.contains(&p.stage) {
                reported.push(p.stage);
            }
        },
    ));
    let wall = start.elapsed();

    Ok(Run {
        measured: Measured {
            wall,
            cpu: launcher.cpu_time().unwrap_or(Duration::ZERO),
            peak_mb: outcome.peak_memory_bytes.map(|b| b as f64 / MIB),
        },
        stages: stages::collect(&reported, &work_dir(&data.0).join(CHECKPOINT_DIR)),
        result: outcome.result,
    })
}

/// A data folder that is removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn create(path: PathBuf) -> std::io::Result<Self> {
        if path.exists() {
            std::fs::remove_dir_all(&path)?;
        }
        std::fs::create_dir_all(&path)?;
        Ok(Self(path))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if let Err(e) = std::fs::remove_dir_all(&self.0) {
            eprintln!("map_eval: could not remove {}: {e}", self.0.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_helper_ends_the_build_and_cleans_up() {
        let scratch = tempfile::tempdir().expect("temp dir");
        let run = run(
            &scratch.path().join("no-such-helper.exe"),
            scratch.path(),
            1,
            3,
            1,
        )
        .expect("set up");
        // `spawn_helper` may report a missing file as a failed start.
        assert!(
            matches!(run.result, Err(Build3dError::Missing | Build3dError::Start)),
            "{:?}",
            run.result
        );
        assert!(run.stages.is_empty());
        assert_eq!(run.measured.cpu, Duration::ZERO);
        let left = std::fs::read_dir(scratch.path()).expect("read").count();
        assert_eq!(left, 0, "the data folder was not removed");
    }
}
