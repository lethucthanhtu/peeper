//! The 3D site map first build, app side (ADR-0073, plan P0.4 and P0.5).
//!
//! The build itself runs in `peeper-stitch build3d` (see [`camdeck_pano::protocol::build3d`]).
//! This module decides whether this PC may run it ([`gate`], [`probe`]), starts the helper and
//! reads its answers ([`runner`], [`talk`]), and installs the finished map over the 2D site file
//! only when that file has not changed meanwhile ([`install`]). A build that ends any other way
//! leaves the 2D site file exactly as it was, and no state of the build ([`state`]) blocks
//! the 2D map or the owner's edits.

pub mod error;
pub mod flight;
pub mod flow;
pub mod gate;
pub mod install;
pub mod probe;
pub mod runner;
pub mod state;
mod talk;

pub use error::Build3dError;
pub use flight::{Flight, Flights};
pub use flow::{Blocker, Build3d, Build3dEffect, Build3dMsg};
pub use gate::{Deferral, Machine, Profile, Readiness, Refusal, assess};
pub use install::{FsSiteInstall, SiteInstall, StagedInstall, remove_work, work_dir};
pub use probe::{MachineProbe, ProbeError, SystemProbe};
pub use runner::{HelperLauncher, Launcher, Outcome, run, run_until, run_with_timeout};
pub use state::Build3dState;
pub use talk::Progress;
