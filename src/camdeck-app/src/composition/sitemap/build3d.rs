//! Runs the effects of the 3D first build (ADR-0073) for the composition root.
//!
//! The helper's work and the install share one data folder with the 2D map, so this keeps three
//! promises:
//!
//! - one build per data folder: the folder is claimed on the reducer's thread when Start is
//!   asked, so a second Start is refused and a Cancel that follows always finds the build;
//! - the finished map reaches the disk through the same ordered save queue as every 2D save
//!   ([`Runner::ordered_save`]), so an older 2D save can never land over it, and a newer one
//!   (the in-memory map already is the 3D map) lands on top of it;
//! - the work folder is deleted only after the map is installed and no helper runs. After a
//!   failure, a timeout or a cancel it stays, so the next build resumes from its checkpoints.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use camdeck_core::traits::BoxFuture;
use camdeck_sitemap::model::SiteFile;

use super::{Notifier, Runner, Runtime, blocking};
use crate::build3d::runner::{TIMEOUT, build_job};
use crate::build3d::{
    Build3dEffect, Build3dError, Build3dMsg, Flight, Flights, HelperLauncher, Launcher,
    MachineProbe, Outcome, ProbeError, Profile, Progress, StagedInstall, SystemProbe, assess,
    remove_work, run_until,
};
use crate::sitemap::SitemapMsg;
use crate::state::Msg;

/// Sends a message of the 3D build back to the reducer.
pub(super) type Send3d = Arc<dyn Fn(Build3dMsg) + Send + Sync>;

/// What the 3D effects act on; every part is a fake in the tests.
#[derive(Clone)]
pub(super) struct Build3dEnv {
    pub(super) root: PathBuf,
    pub(super) probe: Arc<dyn MachineProbe>,
    /// `None` when the helper is not beside the app.
    pub(super) launcher: Option<Arc<dyn Launcher>>,
    pub(super) flights: Arc<Flights>,
    pub(super) limit: Duration,
}

impl Build3dEnv {
    /// The real one: this PC's probe and the process-wide guard. The helper is not looked for
    /// yet; only a start needs it, see [`Build3dEnv::with_helper`].
    pub(super) fn production(root: PathBuf) -> Self {
        Self {
            root,
            probe: Arc::new(SystemProbe),
            launcher: None,
            flights: Flights::shared(),
            limit: TIMEOUT,
        }
    }

    /// This env with the helper that sits beside the app, or none when it is not there.
    pub(super) fn with_helper(mut self) -> Self {
        self.launcher = HelperLauncher::next_to_app(self.root.clone())
            .ok()
            .map(|l| Arc::new(l) as Arc<dyn Launcher>);
        self
    }

    /// Starts one effect. A claim on the data folder is made now; the rest runs in the future.
    pub(super) fn begin(
        &self,
        runner: Runner,
        effect: Build3dEffect,
        send: Send3d,
    ) -> BoxFuture<'static, ()> {
        let env = self.clone();
        match effect {
            Build3dEffect::Cancel => {
                self.flights.cancel(&self.root);
                Box::pin(async {})
            }
            Build3dEffect::Check => Box::pin(async move { send(env.check().await) }),
            Build3dEffect::Start(profile) => {
                let claim = self.flights.enter(&self.root);
                Box::pin(async move {
                    send(match claim {
                        Ok(flight) => env.start(flight, profile, &send).await,
                        Err(e) => ended(None, e),
                    });
                })
            }
            Build3dEffect::Install {
                site,
                peak_memory_bytes,
            } => Box::pin(async move { send(env.install(runner, *site, peak_memory_bytes).await) }),
        }
    }

    async fn check(&self) -> Build3dMsg {
        let (probe, root) = (Arc::clone(&self.probe), self.root.clone());
        let answer = blocking(move || probe.machine(&root).map(|m| assess(&m))).await;
        // A probe that panicked is as good as one that could not measure.
        Build3dMsg::Checked(answer.unwrap_or(Err(ProbeError::Cpus)))
    }

    /// Runs the helper and answers with the built map, or why there is none. The folder is
    /// freed before the answer, so the install that follows is allowed to clean it.
    async fn start(&self, flight: Flight, profile: Profile, send: &Send3d) -> Build3dMsg {
        let Some(launcher) = &self.launcher else {
            return ended(None, Build3dError::Missing);
        };
        let job = build_job(&self.root, &profile);
        let installer = StagedInstall::new(&self.root);
        let report = Arc::clone(send);
        let outcome = run_until(
            launcher.as_ref(),
            &job,
            &installer,
            self.limit,
            flight.cancelled(),
            move |p: Progress| report(Build3dMsg::Progress(p)),
        )
        .await;
        drop(flight);
        let peak = outcome.peak_memory_bytes;
        if let Err(e) = outcome.result {
            return ended(peak, e);
        }
        let built = installer
            .take()
            .and_then(|bytes| SiteFile::from_bytes(&bytes).ok())
            .filter(|opened| !opened.read_only);
        match built {
            Some(opened) => Build3dMsg::Built {
                site: Box::new(opened.file),
                peak_memory_bytes: peak,
            },
            None => ended(peak, Build3dError::BadResult),
        }
    }

    /// Saves the built map through the ordered queue, then cleans up the work folder.
    async fn install(&self, runner: Runner, site: SiteFile, peak: Option<u64>) -> Build3dMsg {
        let saved = blocking(move || runner.ordered_save(&site)).await;
        match saved {
            // Superseded: a newer save, which holds this map and the edits after it, was
            // written already, so the map is installed all the same.
            Some(Ok(_)) => {
                if self.flights.idle(&self.root)
                    && let Err(e) = remove_work(&self.root)
                {
                    tracing::warn!(kind = %e.kind(), "3d build: the work folder was not deleted");
                }
                Build3dMsg::Installed {
                    peak_memory_bytes: peak,
                }
            }
            Some(Err(e)) => {
                tracing::warn!(error = %e, "3d build: the map was not saved");
                ended(peak, Build3dError::Install)
            }
            None => ended(peak, Build3dError::Install),
        }
    }
}

/// The build ended with `error` and no map.
fn ended(peak_memory_bytes: Option<u64>, error: Build3dError) -> Build3dMsg {
    Build3dMsg::Ended(Outcome {
        peak_memory_bytes,
        result: Err(error),
    })
}

/// Entry from the composition root: runs one 3D effect in the background.
pub(super) fn run(rt: &Runtime, runner: Runner, effect: Build3dEffect, n: Notifier) {
    let mut env = Build3dEnv::production(rt.data_dir().root().to_path_buf());
    if matches!(effect, Build3dEffect::Start(_)) {
        env = env.with_helper();
    }
    let send: Send3d = Arc::new(move |m| n.send(Msg::Sitemap(SitemapMsg::Build3d(m))));
    rt.handle.spawn(env.begin(runner, effect, send));
}
