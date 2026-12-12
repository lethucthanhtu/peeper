//! Build-map state machine and the one-question picker (task M3).
//!
//! The machine is pure: [`update`] takes a message and returns the [`BuildEffect`]s the app
//! should carry out. No effect can move a camera; P0 only reads pictures the cameras already
//! produce (the exhaustive test `no_ptz_effect_in_p0` keeps it so).

use std::collections::{BTreeMap, BTreeSet};

use crate::key::CameraKey;

mod flow;
mod geometry;
mod outcome;
mod question;
#[cfg(test)]
mod tests;

pub use flow::update;
pub use geometry::{CameraKeyId, SiteCues, merge_findings};
pub use outcome::{Outcome, Summary};
pub use question::{Answer, Question, QuestionInputs, pick_question, wrap_deg};

/// Main-stream stills grabbed per camera.
pub const STILLS_PER_CAMERA: u8 = 5;
/// Seconds between two stills of one camera.
pub const STILL_SPACING_S: u16 = 20;

/// Where a build is, as the UI shows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum BuildState {
    /// No build running and no draft in this session.
    #[default]
    Idle,
    /// Waiting for stills from every camera.
    Capturing,
    /// Looking for the ground in the usable pictures.
    Analysing {
        /// Cameras analysed so far.
        done: usize,
        /// Cameras to analyse.
        of: usize,
    },
    /// Every camera is analysed and the solver is placing them; the stills are gone.
    Draft,
    /// The draft is saved and shown with this one question.
    Asking(Question),
    /// The map is built and saved.
    Ready,
    /// The build stopped; the text is shown to the owner.
    Failed(String),
}

/// What the stills of one camera turned out to be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Frames {
    /// Daylight colour pictures, usable for the ground plane.
    Day,
    /// Night or infrared pictures: skipped, the camera keeps its last place.
    Night,
    /// No picture could be grabbed: skipped, the camera keeps its last place.
    Unavailable,
}

/// Input to the state machine.
#[derive(Clone, Debug, PartialEq)]
pub enum BuildMsg {
    /// The owner pressed "Build map" for these cameras.
    Start {
        /// Every canonical camera of the site.
        cams: Vec<CameraKey>,
        /// The cameras among `cams` the app knows are offline: no still is asked of them.
        offline: Vec<CameraKey>,
    },
    /// The stills of one camera are in (or could not be taken).
    Grabbed {
        /// The camera.
        cam: CameraKey,
        /// What the stills are.
        frames: Frames,
    },
    /// One camera's analysis finished.
    Analysed {
        /// The camera.
        cam: CameraKey,
        /// Whether a ground plane was found.
        ok: bool,
    },
    /// The solver finished; these are the values that remain uncertain.
    Solved(QuestionInputs),
    /// The owner answered the question card.
    Answered(Answer),
    /// The owner pressed Cancel (or closed the card).
    Cancel,
    /// Something outside the machine failed (disk, helper); the text is shown.
    Failed(String),
}

/// A value the owner confirmed, to be fed to the next solve as owner-set.
#[derive(Clone, Debug, PartialEq)]
pub struct Confirmed {
    /// The question that was answered.
    pub question: Question,
    /// The confirmed or typed value: metres, or degrees for a heading.
    pub value: f32,
}

/// Work for the app to do. None of these moves a camera.
#[derive(Clone, Debug, PartialEq)]
pub enum BuildEffect {
    /// Grab `n` main-stream stills `spacing_s` seconds apart from the live stream.
    GrabStills {
        /// The camera.
        cam: CameraKey,
        /// How many stills.
        n: u8,
        /// Seconds between stills.
        spacing_s: u16,
    },
    /// Analyse the stills of this camera.
    Analyse(CameraKey),
    /// Place the cameras and fill the grid, with the owner's confirmed value if there is one.
    Solve(Option<Confirmed>),
    /// Write the site file atomically.
    Save,
    /// Delete every temporary still of this build.
    DeleteStills,
    /// Show this question card.
    Ask(Question),
}

/// A build in progress: the visible [`BuildState`] plus the bookkeeping behind it.
#[derive(Clone, Debug, Default)]
pub struct Build {
    state: BuildState,
    /// Every camera of the build, in start order; each ends in the site file.
    cams: Vec<CameraKey>,
    /// How each camera ended, once known.
    outcomes: BTreeMap<CameraKey, Outcome>,
    /// Cameras whose stills have not arrived yet.
    waiting: BTreeSet<CameraKey>,
    /// Cameras with usable daytime stills, in start order.
    usable: Vec<CameraKey>,
    /// Cameras whose analysis has not finished yet.
    pending: BTreeSet<CameraKey>,
    /// Whether this build already asked its one question.
    asked: bool,
}

impl Build {
    /// The state to draw.
    pub fn state(&self) -> &BuildState {
        &self.state
    }

    /// Whether a build is under way (taking stills, analysing, placing or asking its question):
    /// a new start is ignored until it ends.
    pub fn is_busy(&self) -> bool {
        matches!(
            self.state,
            BuildState::Capturing
                | BuildState::Analysing { .. }
                | BuildState::Draft
                | BuildState::Asking(_)
        )
    }
}
