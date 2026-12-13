//! Runs `peeper-stitch build3d` and installs its result (ADR-0073, plan P0.4).
//!
//! The helper starts through the shared helper launcher: a kill-on-close Job Object with the
//! [`MEMORY_MB`] cap. The app writes one request line, reads reply lines until the result, and
//! only then reads `result.json` from the work folder. The 2D site file is replaced only when
//! the result is a valid site file and the 2D file has not changed since the build began; in
//! every other case it is not touched.

use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use camdeck_bridge::host::spawner::Child;
use camdeck_pano::protocol::build3d::{JOB_TIMEOUT, Job, RESULT_FILE, SUBCOMMAND};
use camdeck_sitemap::model::SiteFile;
use sha2::{Digest, Sha256};

use super::error::Build3dError;
use super::gate::Profile;
use super::install::{SiteInstall, site_path, work_dir};
use super::talk::{Progress, talk};

/// The helper's file name, next to the app's own.
pub const HELPER: &str = "peeper-stitch.exe";
/// The helper's memory cap in MB. The 3D build holds more than a panorama stitch does.
pub const MEMORY_MB: u32 = 2048;
/// The longest a build may run before it is killed. The helper's own limit
/// ([`JOB_TIMEOUT`]) is a few minutes shorter, so a slow build ends with the helper's typed
/// timeout reply rather than a kill.
pub const TIMEOUT: Duration = Duration::from_secs(3600);

/// How much sooner the helper gives up than the app.
const HELPER_MARGIN_S: u64 = 3 * 60;
const _: () = assert!(JOB_TIMEOUT.as_secs() + HELPER_MARGIN_S <= TIMEOUT.as_secs());
/// How long to wait for the helper to confirm its exit after the kill.
const EXIT_WAIT: Duration = Duration::from_secs(10);

/// The helper's command line.
pub const ARGS: [&str; 1] = [SUBCOMMAND];

/// How a build ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    /// The most memory the helper's process tree committed, when the platform counted it and
    /// the helper started. Reported on failure too: after an out-of-memory end it is the clue.
    pub peak_memory_bytes: Option<u64>,
    /// `Ok` when the 3D map was installed; otherwise why not. On an error the 2D site file is
    /// as it was.
    pub result: Result<(), Build3dError>,
}

/// Starts the helper. A trait so tests run without a process.
pub trait Launcher: Send + Sync {
    /// Starts the helper with `args` inside a job capped at `memory_mb`.
    fn launch(&self, args: &[String], memory_mb: u32) -> io::Result<Child>;
}

/// The real launcher: the shared helper job from the bridge crate.
#[derive(Clone, Debug)]
pub struct HelperLauncher {
    exe: PathBuf,
    data_dir: PathBuf,
}

impl HelperLauncher {
    /// A launcher for the helper at `exe`.
    pub fn at(exe: PathBuf, data_dir: PathBuf) -> Self {
        Self { exe, data_dir }
    }

    /// A launcher for the helper that sits next to the running app.
    pub fn next_to_app(data_dir: PathBuf) -> Result<Self, Build3dError> {
        let app = std::env::current_exe().map_err(|_| Build3dError::Missing)?;
        Ok(Self::at(helper_beside(&app)?, data_dir))
    }
}

/// The helper file beside `app`, when it is there.
fn helper_beside(app: &Path) -> Result<PathBuf, Build3dError> {
    let path = app.with_file_name(HELPER);
    if path.is_file() {
        Ok(path)
    } else {
        Err(Build3dError::Missing)
    }
}

impl Launcher for HelperLauncher {
    fn launch(&self, args: &[String], memory_mb: u32) -> io::Result<Child> {
        camdeck_bridge::host::job::spawn_helper(&self.exe, &self.data_dir, args, memory_mb)
    }
}

/// The request for a build under `data_root` with the gate's `profile`.
pub fn build_job(data_root: &Path, profile: &Profile) -> Job {
    Job {
        site: site_path(data_root).to_string_lossy().into_owned(),
        work: work_dir(data_root).to_string_lossy().into_owned(),
        threads: profile.threads,
        resolution: profile.resolution,
    }
}

/// Runs a build for [`TIMEOUT`]; see [`run_with_timeout`].
pub async fn run(
    launcher: &dyn Launcher,
    job: &Job,
    installer: &dyn SiteInstall,
    on_progress: impl FnMut(Progress),
) -> Outcome {
    run_with_timeout(launcher, job, installer, TIMEOUT, on_progress).await
}

/// Runs a build that may take `limit` and installs its result.
///
/// On any error the 2D site file is as it was. `on_progress` gets each progress line.
pub async fn run_with_timeout(
    launcher: &dyn Launcher,
    job: &Job,
    installer: &dyn SiteInstall,
    limit: Duration,
    on_progress: impl FnMut(Progress),
) -> Outcome {
    let never = std::future::pending();
    run_until(launcher, job, installer, limit, never, on_progress).await
}

/// Runs a build like [`run_with_timeout`] that also ends with [`Build3dError::Cancelled`] when
/// `stop` completes first. A stopped build kills the helper and keeps its work folder, so the
/// next run resumes from its checkpoints.
pub async fn run_until(
    launcher: &dyn Launcher,
    job: &Job,
    installer: &dyn SiteInstall,
    limit: Duration,
    stop: impl Future<Output = ()>,
    on_progress: impl FnMut(Progress),
) -> Outcome {
    let mut peak_memory_bytes = None;
    let budget = Budget { limit, stop };
    let result = build(
        launcher,
        job,
        installer,
        budget,
        on_progress,
        &mut peak_memory_bytes,
    )
    .await;
    Outcome {
        peak_memory_bytes,
        result,
    }
}

/// When a build must end early: after `limit`, or as soon as `stop` completes.
struct Budget<S> {
    limit: Duration,
    stop: S,
}

/// The build behind [`run_until`]; stores the helper's peak memory in `peak` as soon
/// as the helper has ended, whatever the result.
async fn build(
    launcher: &dyn Launcher,
    job: &Job,
    installer: &dyn SiteInstall,
    budget: Budget<impl Future<Output = ()>>,
    on_progress: impl FnMut(Progress),
    peak: &mut Option<u64>,
) -> Result<(), Build3dError> {
    let before = digest(installer)?;
    let args = ARGS.map(str::to_owned);
    let child = launcher.launch(&args, MEMORY_MB).map_err(|e| {
        tracing::warn!(kind = %e.kind(), "3d build helper did not start");
        if e.kind() == io::ErrorKind::NotFound {
            Build3dError::Missing
        } else {
            Build3dError::Start
        }
    })?;
    let Child {
        mut stdin,
        stdout,
        mut stderr,
        handle,
    } = child;
    // An unread stderr pipe that fills up would stall the helper.
    let drain = tokio::spawn(async move {
        let _ = tokio::io::copy(&mut stderr, &mut tokio::io::sink()).await;
    });
    let talking = tokio::time::timeout(budget.limit, talk(&mut stdin, stdout, job, on_progress));
    let talked = tokio::select! {
        talked = talking => talked.map_err(|_| Build3dError::Timeout),
        () = budget.stop => Err(Build3dError::Cancelled),
    };
    // The job object keeps the peak until the handle is dropped, so ask before the kill.
    *peak = handle.peak_memory_bytes();
    handle.kill();
    // Nothing may touch the work folder until the helper is gone; a stuck exit is not waited out.
    if tokio::time::timeout(EXIT_WAIT, handle.wait())
        .await
        .is_err()
    {
        tracing::warn!("3d build helper did not confirm its exit");
    }
    drain.abort();
    tracing::info!(peak_memory_bytes = *peak, "3d build helper ended");
    talked??;
    install_result(job, installer, before)
}

/// A fingerprint of the 2D site file: `None` when there is no file.
type Fingerprint = Option<[u8; 32]>;

fn digest(installer: &dyn SiteInstall) -> Result<Fingerprint, Build3dError> {
    let bytes = installer.current().map_err(|_| Build3dError::Site)?;
    Ok(bytes.map(|b| Sha256::digest(b).into()))
}

/// Checks the helper's result file and, when the 2D file is unchanged since `before`, installs it.
fn install_result(
    job: &Job,
    installer: &dyn SiteInstall,
    before: Fingerprint,
) -> Result<(), Build3dError> {
    let bytes = std::fs::read(Path::new(&job.work).join(RESULT_FILE))
        .map_err(|_| Build3dError::BadResult)?;
    match SiteFile::from_bytes(&bytes) {
        Ok(opened) if !opened.read_only => {}
        _ => return Err(Build3dError::BadResult),
    }
    if digest(installer)? != before {
        return Err(Build3dError::Stale);
    }
    installer.install(&bytes).map_err(|e| {
        tracing::warn!(kind = %e.kind(), "3d map could not be saved");
        Build3dError::Install
    })
}

#[cfg(test)]
pub(crate) mod fake;
#[cfg(test)]
mod tests;
