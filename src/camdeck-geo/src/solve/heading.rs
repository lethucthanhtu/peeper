//! What a placed camera's heading rests on, and headings the owner fixed by hand (ADR-0068).
//!
//! Shared ground points pin the relative heading of two cameras; a hand-off across ground no
//! camera sees does not (ADR-0067), so a camera reached only through hand-offs has a usable
//! position but a guessed heading. The owner can then fix that heading, and the solve treats it
//! as exact.

use super::link::{Link, rotate, wrap};

/// What a placement's heading rests on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heading {
    /// Camera 0, whose heading defines the map's frame.
    Reference,
    /// Shared ground points along the whole chain from camera 0 or from an owner-set heading.
    Overlap,
    /// Set by the owner: exact, and kept by every later solve.
    Owner,
    /// Only hand-offs across unseen ground: the position is usable, the heading is a guess.
    HandOff,
}

impl Heading {
    /// True when no overlap and no owner answer constrain the heading, so asking the owner for
    /// it is worth a question.
    pub fn needs_owner(self) -> bool {
        self == Self::HandOff
    }
}

/// A heading the owner set for one camera: a hard constraint on the solve.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FixedHeading {
    /// The camera, as an index into the solve.
    pub cam: usize,
    /// Its heading in radians, clockwise from the map's +y (the frame the owner saw).
    pub yaw: f32,
}

/// The owner's heading of each of the `cams` cameras, if one is usable (the last one wins).
pub(super) fn owner_yaws(fixed: &[FixedHeading], cams: usize) -> Vec<Option<f64>> {
    let mut yaws = vec![None; cams];
    for f in fixed.iter().filter(|f| f.cam < cams && f.yaw.is_finite()) {
        yaws[f.cam] = Some(wrap(f64::from(f.yaw)));
    }
    yaws
}

/// `link` with its heading replaced by the owner's exact one, turned about its pivot: the point
/// the evidence placed stays put and the camera swings round it.
pub(super) fn pinned(link: Link, yaw: f64) -> Link {
    let (was, now) = (rotate(link.pivot, link.yaw), rotate(link.pivot, yaw));
    let s = link.scale;
    Link {
        t: [
            link.t[0] + s * (was[0] - now[0]),
            link.t[1] + s * (was[1] - now[1]),
        ],
        yaw,
        yaw_var: 0.0,
        yaw_seen: true,
        ..link
    }
}

#[cfg(test)]
mod tests;
