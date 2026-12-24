//! Headings the map only guessed, and forgetting an owner heading when a camera moved.
//!
//! A heading is a guess when nothing that sees the same ground pinned it: the camera is placed
//! only through hand-offs (`Auto(Transit)`), or not linked at all (`Default`) and not the origin
//! camera, whose heading defines the frame. Build map asks the owner for these (ADR-0068).

use camdeck_geo::{Estimate, Method, Source};

use super::site::{OwnerEdit, SiteFile};
use crate::key::CameraKey;

impl SiteFile {
    /// Cameras whose heading is a guess, with that guess in degrees, in camera order (a camera
    /// with several views is represented by its first view).
    pub fn guessed_headings(&self) -> Vec<(CameraKey, Estimate<f32>)> {
        let mut out: Vec<(CameraKey, Estimate<f32>)> = Vec::new();
        let mut last: Option<&CameraKey> = None;
        for (view, pose) in &self.cameras {
            if last == Some(&view.camera) {
                continue;
            }
            last = Some(&view.camera);
            if self.heading_guessed(&view.camera, pose.yaw_deg.source) {
                out.push((view.camera.clone(), pose.yaw_deg));
            }
        }
        out
    }

    /// Drop the owner's heading for every view of `cam` (the camera was marked moved), so the
    /// next build places it from evidence again. Other edits stay.
    pub fn forget_heading(&mut self, cam: &CameraKey) {
        self.edits.retain(|view, edits| {
            if view.camera == *cam {
                edits.retain(|e| !matches!(e, OwnerEdit::CameraYaw(_)));
            }
            !edits.is_empty()
        });
    }

    /// Whether a heading of `cam` that came from `source` is a guess.
    pub fn heading_guessed(&self, cam: &CameraKey, source: Source) -> bool {
        match source {
            Source::Auto(Method::Transit) => true,
            Source::Default => *cam != self.origin.camera,
            Source::Auto(_) | Source::OwnerSet => false,
        }
    }
}

#[cfg(test)]
mod tests;
