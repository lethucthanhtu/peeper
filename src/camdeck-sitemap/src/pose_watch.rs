//! PTZ moves invalidate poses; settling re-validates them (task M2).
//!
//! This module only reacts to moves the rest of the app already made or saw. Nothing here can
//! command a camera.

use std::time::{Duration, Instant};

use crate::key::{CameraKey, View};
use crate::pose::{CameraPose, PoseState};
use crate::story::StoryEngine;

/// How long to wait for the picture to settle when no scene-jump report arrives.
pub const SETTLE_TIMEOUT: Duration = Duration::from_secs(10);

/// What moved the camera.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MoveCause {
    /// The owner, gamepad or an agent moved it.
    Manual,
    /// A scheduled or owner recall of a numbered preset.
    ScheduledPreset(u8),
    /// A tap-to-point on the picture.
    TapToPoint,
}

/// A move happened at `t`: the pose no longer applies. A preset recall remembers which view it
/// aimed at so that view can be re-validated; a second move restarts the wait.
pub fn on_ptz(s: &mut PoseState, cause: MoveCause, t: Instant) {
    let expect = match cause {
        MoveCause::ScheduledPreset(n) => Some(View::Preset(n)),
        MoveCause::Manual | MoveCause::TapToPoint => None,
    };
    *s = PoseState::Settling { since: t, expect };
}

/// Whether the settled frame should be matched against the stored reference now: the detector
/// reported the scene stopped jumping, or [`SETTLE_TIMEOUT`] passed since the last move.
pub fn ready_to_match(s: &PoseState, scene_settled: bool, now: Instant) -> bool {
    match s {
        PoseState::Settling { since, .. } => {
            scene_settled || now.saturating_duration_since(*since) >= SETTLE_TIMEOUT
        }
        PoseState::Unknown { .. } | PoseState::Known { .. } => false,
    }
}

/// The settled frame was compared with the stored reference still of `view`. `reference` is the
/// stored pose of that view, if there is one. Only a match against a stored pose restores it;
/// otherwise the pose stays unknown until the next build. Does nothing unless settling.
pub fn on_settled(
    s: &mut PoseState,
    view: View,
    reference: Option<&CameraPose>,
    matches_reference: bool,
) {
    let PoseState::Settling { since, .. } = *s else {
        return;
    };
    *s = match reference {
        Some(pose) if matches_reference => PoseState::Known {
            view,
            pose: pose.clone(),
        },
        _ => PoseState::Unknown { since },
    };
}

/// Bring the story engine in line with the pose: a camera whose pose is not known shows "camera
/// moved", produces no expectations and learns no zones; a known one resumes.
pub fn sync_story(s: &PoseState, camera: &CameraKey, story: &mut StoryEngine) {
    if s.is_known() {
        story.resume_camera(camera);
    } else {
        story.pause_camera(camera);
    }
}

#[cfg(test)]
mod tests;
