//! Which way a camera looks right now, for the facing marks on the map (ADR-0068, notes of
//! 2026-12-10).
//!
//! The map stores one heading per camera view. A PTZ camera that moved no longer looks that
//! way, so the shown heading is worked out from what Peeper already knows, in this order:
//! 1. the pan the camera itself reported (the PTZ observer's ONVIF `position()` reads), turned
//!    from the pan it reported while its stored home view still applied ([`PanTrack`]);
//! 2. the stored pose of the preset view a recall aimed at;
//! 3. otherwise the camera moved and its direction is unknown until the map matches a view
//!    again.
//!
//! Nothing here asks a camera anything or moves one: it only combines readings.

use crate::build::wrap_deg;
use crate::key::View;
use crate::pose::PoseState;

/// Degrees of pan per unit of the ONVIF generic pan space when the camera's range was never
/// measured: `-1..1` spans a full turn, and a larger value turns clockwise seen from above (an
/// upright camera). Cameras with a shorter pan range stretch it over the same space, so such a
/// heading is an approximation until the range is measured (ADR-0074).
pub const PAN_DEG_PER_UNIT: f32 = 180.0;

/// Pan differences below this many generic units are reading noise (as the PTZ observer's).
const PAN_NOISE: f32 = 0.005;

/// A turn of less than this from the stored heading still shows the stored heading.
const SAME_DEG: f32 = 1.0;

/// Where a shown heading comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FacingSource {
    /// The stored pose of the view applies (built, kept, or set by the owner).
    Stored,
    /// The stored pose of the preset view the last recall aimed at.
    Preset(u8),
    /// The pan the camera reported, turned from its stored home heading.
    Reported,
}

/// A heading to draw.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Heading {
    /// Degrees clockwise from map up, in `0..360`.
    pub yaw_deg: f32,
    /// Where it comes from.
    pub source: FacingSource,
    /// The stored heading it rests on is a guess (`SiteFile::guessed_headings`).
    pub guessed: bool,
}

/// Which way a camera looks now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Facing {
    /// The camera looks this way.
    Known(Heading),
    /// The camera moved and nothing says where it looks now.
    Unknown,
}

impl Facing {
    /// The heading, when known.
    pub fn heading(&self) -> Option<Heading> {
        match self {
            Self::Known(h) => Some(*h),
            Self::Unknown => None,
        }
    }
}

/// The pan readings of one PTZ camera, kept in memory only.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PanTrack {
    /// The pan read while the stored home view applied: the stored heading's pan.
    anchor: Option<f32>,
    /// The latest pan read since the camera last moved, if any.
    last: Option<f32>,
}

impl PanTrack {
    /// Records a pan reading; `home_applies` says whether the stored home view still applies,
    /// and the first reading while it does becomes the anchor. Returns whether anything changed
    /// (a repeat within the reading noise does not).
    pub fn report(&mut self, pan: f32, home_applies: bool) -> bool {
        if !pan.is_finite() {
            return false;
        }
        let mut changed = false;
        if self.anchor.is_none() && home_applies {
            self.anchor = Some(pan);
            changed = true;
        }
        if self.last.is_none_or(|last| (last - pan).abs() > PAN_NOISE) {
            self.last = Some(pan);
            changed = true;
        }
        changed
    }

    /// The camera is being moved: the last reading no longer says where it looks.
    pub fn moved(&mut self) {
        self.last = None;
    }

    /// How far the camera turned from its stored home heading, degrees in `-180..180`, with
    /// `deg_per_unit` degrees per generic unit ([`PAN_DEG_PER_UNIT`] when not measured).
    pub fn turned_deg(&self, deg_per_unit: f32) -> Option<f32> {
        let turned = (self.last? - self.anchor?) * deg_per_unit;
        Some(wrap_deg(turned + 180.0) - 180.0)
    }
}

/// What is known about one camera for [`facing`].
#[derive(Clone, Copy, Debug)]
pub struct Clues<'a> {
    /// The pose state of the camera's view drawn on the map (its home view); `None` when the
    /// tracker has none, which means the stored pose applies.
    pub state: Option<&'a PoseState>,
    /// The stored heading of that view, degrees.
    pub stored_yaw: f32,
    /// How far the camera turned from that heading by its own report ([`PanTrack`]).
    pub turned_deg: Option<f32>,
    /// The stored heading is a guess.
    pub guessed: bool,
}

/// Which way the camera of `clues` looks now. `view_yaw` gives the stored heading of another
/// view of the same camera (a preset view), if the map has one.
pub fn facing(clues: &Clues<'_>, view_yaw: impl Fn(View) -> Option<f32>) -> Facing {
    let known = |yaw_deg: f32, source| {
        Facing::Known(Heading {
            yaw_deg: wrap_deg(yaw_deg),
            source,
            guessed: clues.guessed,
        })
    };
    let reported = clues
        .turned_deg
        .map(|turned| known(clues.stored_yaw + turned, FacingSource::Reported));
    match clues.state {
        None | Some(PoseState::Known { .. }) => match (clues.turned_deg, reported) {
            // Turned outside Peeper (the vendor app, a remote): the report wins.
            (Some(turned), Some(r)) if turned.abs() >= SAME_DEG => r,
            _ => {
                let yaw = clues
                    .state
                    .and_then(PoseState::pose)
                    .map_or(clues.stored_yaw, |p| p.yaw_deg.value);
                known(yaw, FacingSource::Stored)
            }
        },
        Some(PoseState::Settling { expect, .. }) => reported
            .or_else(|| match expect {
                Some(view @ View::Preset(n)) => {
                    view_yaw(*view).map(|yaw| known(yaw, FacingSource::Preset(*n)))
                }
                _ => None,
            })
            .unwrap_or(Facing::Unknown),
        Some(PoseState::Unknown { .. }) => reported.unwrap_or(Facing::Unknown),
    }
}

#[cfg(test)]
mod tests;
