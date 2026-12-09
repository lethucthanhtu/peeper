//! What Build map did with each camera, so the owner is told why a camera was not measured.

use super::Build;
use crate::key::CameraKey;

/// How one camera of a build ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Its pictures showed the ground and it was measured.
    Placed,
    /// Its pictures were night or infrared ones.
    Night,
    /// It gave no picture (offline, or not reachable).
    NoPicture,
    /// Its pictures did not show enough ground.
    NoGround,
}

/// How many cameras of a build ended each way.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    /// Cameras measured from their pictures.
    pub placed: usize,
    /// Cameras skipped for night pictures.
    pub night: usize,
    /// Cameras that gave no picture.
    pub no_picture: usize,
    /// Cameras whose pictures did not show enough ground.
    pub no_ground: usize,
}

impl Summary {
    /// Every camera with an outcome.
    pub fn total(&self) -> usize {
        self.placed + self.night + self.no_picture + self.no_ground
    }

    fn add(mut self, outcome: Outcome) -> Self {
        match outcome {
            Outcome::Placed => self.placed += 1,
            Outcome::Night => self.night += 1,
            Outcome::NoPicture => self.no_picture += 1,
            Outcome::NoGround => self.no_ground += 1,
        }
        self
    }
}

impl Build {
    /// Every camera of the current (or last) build, in start order.
    pub fn cameras(&self) -> &[CameraKey] {
        &self.cams
    }

    /// How `cam` ended, or `None` while it is still being looked at.
    pub fn outcome(&self, cam: &CameraKey) -> Option<Outcome> {
        self.outcomes.get(cam).copied()
    }

    /// The counts of the outcomes so far.
    pub fn summary(&self) -> Summary {
        self.outcomes
            .values()
            .fold(Summary::default(), |s, o| s.add(*o))
    }
}
