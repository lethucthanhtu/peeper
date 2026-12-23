//! Decides from one located live picture whether the camera is at the scan's home place, and
//! asks again once when it is not, in case the camera was still turning. Only a picture that is
//! proven to be new is judged.

use std::time::{Duration, Instant};

use camdeck_pano::geom::equirect::wrap_deg;
use camdeck_pano::manifest::{Anchor, ScanManifest, StitchStatus};
use image::RgbImage;

use super::check::Outcome;
use crate::state::scan::{HomeCheck, ScanBudget};

/// How far the live picture may sit from the home frame, in degrees of yaw, and still be home.
pub(super) const HOME_TOLERANCE_DEG: f64 = 1.5;
/// A pitch further than this from the home frame is no answer, in degrees.
pub(super) const PITCH_LIMIT_DEG: f64 = 5.0;
/// How long to wait before the picture is compared with a newer one.
const FRESH_GAP: Duration = Duration::from_secs(1);
/// How many newer pictures are compared before the stream counts as stalled.
const FRESH_TRIES: u32 = 2;

/// Where the scan's home frame points in the panorama, in degrees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::composition) struct HomePose {
    pub yaw: f64,
    pub pitch: f64,
}

/// The pose of the frame the scan took at its home preset. `None` when the scan has no home
/// preset, no good stitch, or the stitch did not place that frame; another frame is no
/// stand-in for it.
pub(in crate::composition) fn home_pose(manifest: &ScanManifest) -> Option<HomePose> {
    let stitch = manifest.stitch.as_ref()?;
    if stitch.status != StitchStatus::Ok {
        return None;
    }
    let home = Anchor::Preset(manifest.home_preset?);
    let frame = manifest.frames.iter().find(|f| f.anchor == home)?;
    if stitch.unregistered.contains(&frame.index) {
        return None;
    }
    let pose = stitch.poses.iter().find(|p| p.index == frame.index)?;
    (pose.yaw.is_finite() && pose.pitch.is_finite()).then_some(HomePose {
        yaw: pose.yaw,
        pitch: pose.pitch,
    })
}

/// How far `yaw` is from `home`, in degrees, positive to the right. Wrapped so that 359 and 1
/// are two degrees apart.
pub(in crate::composition) fn turned_deg(home: &HomePose, yaw: f64) -> f64 {
    wrap_deg(yaw - home.yaw)
}

/// What one live picture says about `home`. A picture that was not placed, or that sits far off
/// in pitch, says nothing.
pub(in crate::composition) fn judge(home: &HomePose, outcome: Outcome) -> HomeCheck {
    let Outcome::Located(at) = outcome else {
        return HomeCheck::Unknown;
    };
    if (at.pitch - home.pitch).abs() > PITCH_LIMIT_DEG {
        return HomeCheck::Unknown;
    }
    if turned_deg(home, at.yaw).abs() <= HOME_TOLERANCE_DEG {
        HomeCheck::Home
    } else {
        HomeCheck::Elsewhere
    }
}

/// Looks at the camera from `first_grab` on. A camera that is elsewhere may still be turning,
/// so it is looked at once more, [`ScanBudget::HOME_SETTLE`] later, and that second answer stands.
/// Anything but "elsewhere" is final at once.
pub(super) async fn check_home<G, L>(
    home: &HomePose,
    first_grab: Instant,
    mut grab: impl FnMut(Instant) -> G,
    mut locate: impl FnMut(Option<RgbImage>) -> L,
) -> HomeCheck
where
    G: Future<Output = Option<RgbImage>>,
    L: Future<Output = Outcome>,
{
    let first = once(home, first_grab, &mut grab, &mut locate).await;
    if !matches!(first, HomeCheck::Elsewhere) {
        return first;
    }
    let again = Instant::now() + ScanBudget::HOME_SETTLE;
    once(home, again, &mut grab, &mut locate).await
}

/// One look, not before `not_before`, and what it says.
async fn once<G, L>(
    home: &HomePose,
    not_before: Instant,
    grab: &mut impl FnMut(Instant) -> G,
    locate: &mut impl FnMut(Option<RgbImage>) -> L,
) -> HomeCheck
where
    G: Future<Output = Option<RgbImage>>,
    L: Future<Output = Outcome>,
{
    let frame = fresh(not_before, grab).await;
    judge(home, locate(frame).await)
}

/// A picture that was decoded after `not_before`. The tile hands out its latest picture, and on
/// a stalled stream that one can be older than the drive home. A picture that differs from the
/// one grabbed before it is new; when none differs there is no picture.
pub(in crate::composition) async fn fresh<G>(
    not_before: Instant,
    grab: &mut impl FnMut(Instant) -> G,
) -> Option<RgbImage>
where
    G: Future<Output = Option<RgbImage>>,
{
    let first = grab(not_before).await?;
    for _ in 0..FRESH_TRIES {
        let next = grab(Instant::now() + FRESH_GAP).await?;
        if next != first {
            return Some(next);
        }
    }
    None
}

#[cfg(test)]
#[path = "judge_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "home_pose_tests.rs"]
mod home_pose_tests;
