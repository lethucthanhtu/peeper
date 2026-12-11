//! The pluggable unit of a 3D build.

use serde_json::Value;

use super::BuildError;
use crate::protocol::build3d::Resolution;
use crate::stitch::Budget;
use crate::stitch::parallel;

/// One step of a 3D build. Its input is the output of the stage before (the 2D site file for
/// the first stage); its output is saved as the stage's checkpoint, so it must be JSON.
pub trait Stage: Send + Sync {
    /// A short lowercase ASCII name; it is part of the checkpoint file name and of progress.
    fn name(&self) -> &'static str;

    /// The stage's share of the whole build, relative to the other stages' weights.
    fn weight(&self) -> u32 {
        1
    }

    /// The version of the stage's algorithm. Raise it when the stage's output changes for the
    /// same input, so checkpoints from the old version are not reused.
    fn version(&self) -> u32 {
        1
    }

    /// Runs the stage. Long stages call [`StageCtx::check`] between units of work and report
    /// with [`StageCtx::progress`].
    fn run(&self, ctx: &mut StageCtx<'_>, input: Value) -> Result<Value, BuildError>;
}

/// Receives a stage's progress; an error (nobody is listening) stops the build.
pub(super) type Report<'a> = &'a mut dyn FnMut(f32) -> std::io::Result<()>;

/// What a running stage may use: its thread budget, the resolution, the time limit and a
/// progress callback.
pub struct StageCtx<'a> {
    threads: usize,
    resolution: Resolution,
    budget: &'a Budget,
    report: Report<'a>,
    report_error: Option<std::io::Error>,
}

impl<'a> StageCtx<'a> {
    pub(super) fn new(
        threads: usize,
        resolution: Resolution,
        budget: &'a Budget,
        report: Report<'a>,
    ) -> Self {
        Self {
            threads,
            resolution,
            budget,
            report,
            report_error: None,
        }
    }

    /// The first progress error, if reporting failed while the stage ran.
    pub(super) fn finish(mut self) -> Result<(), BuildError> {
        self.report_error.take().map_or(Ok(()), |e| Err(e.into()))
    }

    /// The most worker threads this stage may use.
    pub fn threads(&self) -> usize {
        self.threads
    }

    /// The image resolution this build works at.
    pub fn resolution(&self) -> Resolution {
        self.resolution
    }

    /// `Err(Timeout)` once the build's time limit has passed, `Err(Io)` once progress could
    /// not be reported.
    pub fn check(&mut self) -> Result<(), BuildError> {
        if let Some(e) = self.report_error.take() {
            return Err(e.into());
        }
        self.budget.check().map_err(|_| BuildError::Timeout)
    }

    /// Reports how much of this stage is done, from 0 to 1. A failed report is kept and stops
    /// the stage at its next [`Self::check`] (or when it returns).
    pub fn progress(&mut self, fraction: f32) {
        if self.report_error.is_none()
            && let Err(e) = (self.report)(fraction.clamp(0.0, 1.0))
        {
            self.report_error = Some(e);
        }
    }

    /// Maps `f` over `items` on at most [`Self::threads`] threads, results in input order.
    pub fn map<T: Sync, R: Send>(&self, items: &[T], f: impl Fn(usize, &T) -> R + Sync) -> Vec<R> {
        parallel::map_with(self.threads, items, f)
    }
}

/// The stand-in stage until the 3D estimator (plan P0.3) exists: it checks that its input is
/// a JSON object and passes it on unchanged, so a build's result is the 2D site file.
#[derive(Clone, Copy, Debug, Default)]
pub struct PassThrough;

impl Stage for PassThrough {
    fn name(&self) -> &'static str {
        "site"
    }

    fn run(&self, ctx: &mut StageCtx<'_>, input: Value) -> Result<Value, BuildError> {
        ctx.check()?;
        if !input.is_object() {
            return Err(BuildError::BadSite("not a JSON object".into()));
        }
        ctx.progress(1.0);
        Ok(input)
    }
}
