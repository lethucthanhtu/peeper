//! Runs the stages of a 3D build in order, with checkpoints and a time limit.

use std::path::Path;

use serde_json::Value;

use super::BuildError;
use super::atomic::write_atomic;
use super::checkpoint::{Checkpoints, checkpoint_key};
use super::stage::{Stage, StageCtx};
use crate::protocol::build3d::{Job, RESULT_FILE};
use crate::stitch::Budget;
use crate::stitch::parallel::MAX_THREADS;

mod geometry;
use geometry::Geometry;

/// The worker threads a build may use: what the request asks for, at least one and never more
/// than [`MAX_THREADS`].
pub fn thread_budget(requested: u32) -> usize {
    usize::try_from(requested)
        .unwrap_or(MAX_THREADS)
        .clamp(1, MAX_THREADS)
}

/// An ordered list of stages.
pub struct Pipeline {
    stages: Vec<Box<dyn Stage>>,
}

impl Pipeline {
    /// A pipeline of `stages`, run in order.
    pub fn new(stages: Vec<Box<dyn Stage>>) -> Self {
        Self { stages }
    }

    /// The first-build pipeline the helper runs: the `"geometry"` stage, which turns the site's
    /// top-level `"cues"` into detected walls and buildings under `"spatial"`. A site without
    /// cues comes out unchanged.
    pub fn first_build() -> Self {
        Self::new(vec![Box::new(Geometry)])
    }

    /// Runs the build. `progress` receives the running stage and the fraction of the whole
    /// build done; when it fails (nobody is listening), the build stops with that error. Stages
    /// whose checkpoint matches their input, the resolution and their version are skipped. The result file is
    /// written only when every stage has finished; an old one is removed first, so after a
    /// failure the work folder never holds a result.
    pub fn run(
        &self,
        job: &Job,
        budget: &Budget,
        progress: &mut dyn FnMut(&str, f32) -> std::io::Result<()>,
    ) -> Result<(), BuildError> {
        let work = Path::new(&job.work);
        std::fs::create_dir_all(work)?;
        let result = work.join(RESULT_FILE);
        match std::fs::remove_file(&result) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
        let mut value = read_site(Path::new(&job.site))?;
        let checkpoints = Checkpoints::new(work);
        let threads = thread_budget(job.threads);
        let total: u32 = self.stages.iter().map(|s| s.weight()).sum::<u32>().max(1);
        let mut done = 0u32;
        for (index, stage) in self.stages.iter().enumerate() {
            let name = stage.name();
            let key = checkpoint_key(&value, job.resolution, stage.version());
            let (base, weight) = (done, stage.weight());
            let share = move |within: f32| (base as f32 + within * weight as f32) / total as f32;
            value = match checkpoints.load(index, name, &key) {
                Some(saved) => saved,
                None => {
                    let mut report = |within: f32| progress(name, share(within));
                    let mut ctx = StageCtx::new(threads, job.resolution, budget, &mut report);
                    ctx.check()?;
                    let output = stage.run(&mut ctx, value);
                    ctx.finish()?;
                    let output = output?;
                    checkpoints.save(index, name, &key, &output)?;
                    output
                }
            };
            done += weight;
            progress(name, share(1.0))?;
        }
        let bytes = serde_json::to_vec_pretty(&value).map_err(std::io::Error::other)?;
        write_atomic(&result, &bytes)?;
        Ok(())
    }
}

fn read_site(path: &Path) -> Result<Value, BuildError> {
    let bytes = std::fs::read(path).map_err(|e| BuildError::BadSite(e.to_string()))?;
    let value: Value =
        serde_json::from_slice(&bytes).map_err(|e| BuildError::BadSite(e.to_string()))?;
    if value.is_object() {
        Ok(value)
    } else {
        Err(BuildError::BadSite("not a JSON object".into()))
    }
}

#[cfg(test)]
mod tests;
