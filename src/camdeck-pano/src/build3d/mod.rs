//! The 3D site map first build that `peeper-stitch build3d` runs (ADR-0073, plan P0.4).
//!
//! A build is a [`Pipeline`] of pluggable [`Stage`]s. It reads the 2D site file named in the
//! request, runs each stage on the output of the one before, and writes one checkpoint per
//! finished stage ([`Checkpoints`]) and, at the end, the result file. Every file is written
//! atomically, so a build that is stopped by its time limit or killed leaves only complete
//! files, and the next build with the same input skips the stages that already finished.
//!
//! The limits follow ADR-0073: at most four worker threads (fewer if the request asks), a hard
//! time limit (55 minutes by default, a little under the app's), CPU only, and progress lines at most twice a second
//! ([`ProgressThrottle`]). The memory cap and the below-normal priority come from the Windows
//! job object the app starts the helper in.
//!
//! The 3D estimator (plan P0.3) does not exist yet, so [`Pipeline::first_build`] runs a single
//! [`PassThrough`] stage; the lifecycle around it is the real one.

mod atomic;
mod checkpoint;
mod error;
mod pipeline;
mod serve;
mod stage;
mod throttle;

pub use checkpoint::{Checkpoints, checkpoint_key, fingerprint};
pub use error::BuildError;
pub use pipeline::{Pipeline, thread_budget};
pub use serve::{Build3dConfig, JOB_TIMEOUT, serve_one};
pub use stage::{PassThrough, Stage, StageCtx};
pub use throttle::{MIN_PROGRESS_INTERVAL, ProgressThrottle, eta_seconds};
