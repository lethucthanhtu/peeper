//! The 3D build as the Map screen drives it: a pure reducer from the owner's clicks and the
//! runner's reports to the shown [`Build3dState`] and the work the composition root does.
//!
//! The built map replaces the in-memory map only when that map is still the one the build
//! started from and may be written; otherwise the result is dropped as stale, so an edit made
//! during the build is never lost. If the save of the finished map then fails, the 2D map is put
//! back in memory, so the next edit never writes the 3D map unasked.

use camdeck_sitemap::model::SiteFile;

use super::error::Build3dError;
use super::gate::{Deferral, Profile, Readiness, Refusal};
use super::probe::ProbeError;
use super::runner::Outcome;
use super::state::Build3dState;
use super::talk::Progress;

/// The 3D build's part of the app state.
#[derive(Clone, Debug, Default)]
pub struct Build3d {
    /// What the Map screen shows.
    pub state: Build3dState,
    /// The budget from the last check that said yes.
    profile: Option<Profile>,
    /// The map the running build started from.
    base: Option<SiteFile>,
    /// While the finished map is being saved: the map to go back to if the save fails.
    undo: Option<Undo>,
}

/// The two maps around an install: the 2D one it replaced in memory and the 3D one put there.
#[derive(Clone, Debug)]
struct Undo {
    before: SiteFile,
    after: SiteFile,
}

/// Input to [`update`].
#[derive(Clone, Debug)]
pub enum Build3dMsg {
    /// Ask the gate whether this PC can build now.
    Check,
    /// The gate's answer.
    Checked(Result<Readiness, ProbeError>),
    /// The owner pressed Start.
    Start,
    /// The owner pressed Cancel.
    Cancel,
    /// The helper reported progress.
    Progress(Progress),
    /// The helper finished and its map was read; it is not installed yet.
    Built {
        /// The finished map.
        site: Box<SiteFile>,
        /// The most memory the helper used, when the platform counted it.
        peak_memory_bytes: Option<u64>,
    },
    /// The finished map was saved over the 2D map.
    Installed {
        /// The most memory the helper used, when the platform counted it.
        peak_memory_bytes: Option<u64>,
    },
    /// The build ended without a map to install.
    Ended(Outcome),
}

/// Work for the composition root.
#[derive(Clone, Debug, PartialEq)]
pub enum Build3dEffect {
    /// Measure this PC; answers with [`Build3dMsg::Checked`].
    Check,
    /// Start the helper with this budget; answers with progress, then [`Build3dMsg::Built`] or
    /// [`Build3dMsg::Ended`].
    Start(Profile),
    /// Stop the running helper; its work folder is kept.
    Cancel,
    /// Save the finished map through the site save queue; answers with
    /// [`Build3dMsg::Installed`] or [`Build3dMsg::Ended`].
    Install {
        /// The finished map.
        site: Box<SiteFile>,
        /// The most memory the helper used, when the platform counted it.
        peak_memory_bytes: Option<u64>,
    },
}

/// Why Start cannot be pressed now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blocker {
    /// The gate has not answered yet.
    Checking,
    /// This PC could not be measured.
    Unmeasured(ProbeError),
    /// This PC is below a hard minimum.
    Refused(Refusal),
    /// This PC should wait for a better moment.
    Deferred(Deferral),
    /// There is no 2D map to build from.
    NoMap,
    /// The map file is read-only, so the result could not be saved.
    ReadOnly,
    /// A build is already under way.
    Busy,
}

impl Build3d {
    /// Why Start cannot be pressed for this map, or `None` when it can.
    pub fn blocker(&self, has_map: bool, read_only: bool) -> Option<Blocker> {
        if self.state.is_busy() {
            return Some(Blocker::Busy);
        }
        match self.state {
            Build3dState::Unchecked | Build3dState::Checking => return Some(Blocker::Checking),
            Build3dState::Unmeasured(e) => return Some(Blocker::Unmeasured(e)),
            Build3dState::Unavailable(why) => return Some(Blocker::Refused(why)),
            Build3dState::Waiting(why) => return Some(Blocker::Deferred(why)),
            _ => {}
        }
        if self.profile.is_none() {
            Some(Blocker::Checking)
        } else if !has_map {
            Some(Blocker::NoMap)
        } else if read_only {
            Some(Blocker::ReadOnly)
        } else {
            None
        }
    }
}

/// Applies one message. `site` is the in-memory map; a finished build replaces it.
pub fn update(
    b: &mut Build3d,
    site: &mut Option<SiteFile>,
    read_only: bool,
    msg: Build3dMsg,
) -> Vec<Build3dEffect> {
    match msg {
        Build3dMsg::Check if b.state.is_busy() => vec![],
        Build3dMsg::Check => {
            b.state = Build3dState::Checking;
            vec![Build3dEffect::Check]
        }
        Build3dMsg::Checked(answer) => {
            // A check answered after a run started must not hide that run.
            if b.state.is_busy() {
                return vec![];
            }
            b.profile = match answer {
                Ok(Readiness::Ready(p)) => Some(p),
                _ => None,
            };
            b.state = match answer {
                Ok(readiness) => Build3dState::from_readiness(readiness),
                Err(e) => Build3dState::Unmeasured(e),
            };
            vec![]
        }
        Build3dMsg::Start => match (b.blocker(site.is_some(), read_only), b.profile) {
            (None, Some(profile)) => {
                b.base = site.clone();
                b.state = Build3dState::Starting;
                vec![Build3dEffect::Start(profile)]
            }
            _ => vec![],
        },
        Build3dMsg::Cancel => match b.state {
            Build3dState::Starting | Build3dState::Running { .. } => vec![Build3dEffect::Cancel],
            _ => vec![],
        },
        Build3dMsg::Progress(p) => {
            if matches!(
                b.state,
                Build3dState::Starting | Build3dState::Running { .. }
            ) {
                b.state = p.into();
            }
            vec![]
        }
        Build3dMsg::Built {
            site: built,
            peak_memory_bytes,
        } => {
            let base = b.base.take();
            let Some(before) = base.filter(|before| !read_only && site.as_ref() == Some(before))
            else {
                b.state = Build3dState::Failed {
                    error: Build3dError::Stale,
                    peak_memory_bytes,
                };
                return vec![];
            };
            *site = Some((*built).clone());
            b.undo = Some(Undo {
                before,
                after: (*built).clone(),
            });
            b.state = Build3dState::Installing;
            vec![Build3dEffect::Install {
                site: built,
                peak_memory_bytes,
            }]
        }
        Build3dMsg::Installed { peak_memory_bytes } => {
            b.undo = None;
            b.state = Build3dState::Done { peak_memory_bytes };
            vec![]
        }
        Build3dMsg::Ended(outcome) => {
            b.base = None;
            let undo = b.undo.take();
            b.state = match undo {
                // The save failed: the 2D map goes back unless it was edited meanwhile, in which
                // case the edited map stays (it is saved with the next change) and says so.
                Some(undo) if matches!(b.state, Build3dState::Installing) => {
                    let peak_memory_bytes = outcome.peak_memory_bytes;
                    let error = if site.as_ref() == Some(&undo.after) {
                        *site = Some(undo.before);
                        outcome.result.err().unwrap_or(Build3dError::Install)
                    } else {
                        Build3dError::Unsaved
                    };
                    Build3dState::Failed {
                        error,
                        peak_memory_bytes,
                    }
                }
                _ => Build3dState::from_outcome(outcome),
            };
            vec![]
        }
    }
}

#[cfg(test)]
mod tests;
