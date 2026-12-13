//! Assembling the site file from the per-camera analyses (spec 9.2 and 9.3).

use std::collections::{BTreeMap, BTreeSet};

use camdeck_geo::Estimate;
use camdeck_geo::grid::MAX_CAMERAS;
use camdeck_geo::solve::{Placement, solve_fixed};
use camdeck_sitemap::build::Confirmed;
use camdeck_sitemap::build::Question;
use camdeck_sitemap::model::{Origin, OwnerEdit, SiteFile};
use camdeck_sitemap::mount::{self, Cues};
use camdeck_sitemap::pose::CameraPose;
use camdeck_sitemap::{CameraKey, View, ViewKey};

use super::analysis::CameraAnalysis;
use super::default_estimate;
use super::edit::{clean_edit, distance_edit, views_of};
use super::grid::{draw, regrid};
use super::heading::{fixed_headings, yaw_source};
use super::pairs::pair_evidence;

/// Spacing of cameras that no evidence links to camera 0, metres. They sit on a row beside it
/// and are drawn Rough until a link is found or the owner sets a distance.
const UNLINKED_SPACING_M: f32 = 6.0;
/// How far off the position of an unlinked camera may be, metres (one sigma).
const UNLINKED_SIGMA_M: f32 = 6.0;
/// How far off the overall scale may be, relative (one sigma).
const SCALE_SIGMA: f32 = 0.5;

/// The cameras to build the site from when `offline` ones were skipped (owner decision Q-36).
///
/// An offline camera with a place in `previous` stays in the list, so the build keeps that place
/// and the owner's edits; one without a place is dropped, so it is not newly added.
pub fn without_new_offline(
    cams: &[CameraKey],
    offline: &[CameraKey],
    previous: Option<&SiteFile>,
) -> Vec<CameraKey> {
    let has_place =
        |c: &CameraKey| previous.is_some_and(|p| p.cameras.keys().any(|v| &v.camera == c));
    cams.iter()
        .filter(|c| !offline.contains(c) || has_place(c))
        .cloned()
        .collect()
}

/// The site map for `analyses`, or `None` when there is no camera to place.
///
/// Cameras are ordered by key so a rebuild keeps the same bit per camera. `solve_fixed` places
/// camera 0 at the origin and every camera the pictures link to it (see `pairs`). A camera with
/// no chain of evidence goes on a row beside camera 0, drawn Rough. `appearance` is the owner's
/// setting: when on, the looks in the analyses pair the people of crowded stills. `previous`
/// carries the owner's edits and the names of blind spots over; `confirmed` (an answer to the
/// question card) is recorded as an owner edit. The owner's headings, kept or just answered, are
/// exact in the solve (see `heading`). Each measured camera's inside/outside guess is stored in
/// the spatial section, when there is one (see `camdeck_sitemap::mount`).
pub fn build_site(
    analyses: &[CameraAnalysis],
    confirmed: Option<&Confirmed>,
    previous: Option<&SiteFile>,
    built_at: u64,
    appearance: bool,
) -> Option<SiteFile> {
    let mut sorted: Vec<&CameraAnalysis> = analyses.iter().collect();
    sorted.sort_by(|a, b| a.cam.cmp(&b.cam));
    sorted.dedup_by(|a, b| a.cam == b.cam);
    // A camera that was seen anchors the frame; the last origin first, so kept poses still fit.
    let was_origin = |a: &CameraAnalysis| previous.is_some_and(|p| p.origin.camera == a.cam);
    sorted.sort_by_key(|a| (!a.measured(), !was_origin(a)));
    sorted.truncate(usize::from(MAX_CAMERAS));
    let origin = Origin {
        camera: sorted.first()?.cam.clone(),
    };
    let keys: Vec<&CameraKey> = sorted.iter().map(|a| &a.cam).collect();
    let fixed = fixed_headings(&keys, previous, confirmed);
    let placements = solve_fixed(sorted.len(), &pair_evidence(&sorted, appearance), &fixed);
    let cameras: BTreeMap<ViewKey, CameraPose> = sorted
        .iter()
        .zip(placements)
        .enumerate()
        .map(|(i, (a, placement))| {
            let view = ViewKey {
                camera: a.cam.clone(),
                view: View::Home,
            };
            (view, pose_of(a, placement, i))
        })
        .collect();
    let (grid, spots) = draw(&cameras);
    let scale = default_estimate(1.0, SCALE_SIGMA);
    let fresh = SiteFile::new(origin, cameras, grid, spots, scale, built_at);
    let mut site = match previous {
        Some(old) => old.rebuilt(fresh),
        None => fresh,
    };
    if let Some(c) = confirmed {
        apply_confirmed(&mut site, c);
    }
    let cues: BTreeMap<CameraKey, Cues> = sorted
        .iter()
        .filter(|a| a.measured())
        .map(|a| (a.cam.clone(), Cues { sky: a.sky }))
        .collect();
    mount::fill(&mut site, &cues);
    regrid(&mut site);
    Some(site)
}

/// The site map with every camera of `cams` in it (spec 9.2), or `None` when `cams` is empty.
///
/// A camera with no analysis this time (a night picture, no picture, not enough ground) keeps its
/// views from `previous`, with the owner's edits, as long as the origin is the same camera (else
/// the old places are in another frame). One with no place to keep goes on the unlinked row,
/// drawn Rough, so the owner can drag it; the owner's edits still apply there.
pub fn build_all(
    cams: &[CameraKey],
    analyses: &[CameraAnalysis],
    confirmed: Option<&Confirmed>,
    previous: Option<&SiteFile>,
    built_at: u64,
    appearance: bool,
) -> Option<SiteFile> {
    let missing: Vec<&CameraKey> = cams
        .iter()
        .filter(|c| !analyses.iter().any(|a| a.cam == **c))
        .collect();
    let mut all = analyses.to_vec();
    all.extend(
        missing
            .iter()
            .map(|c| CameraAnalysis::unmeasured((*c).clone())),
    );
    let mut site = build_site(&all, confirmed, previous, built_at, appearance)?;
    // Old places only fit when the frame is the same: the old origin is again camera 0.
    let Some(old) = previous.filter(|old| old.origin == site.origin) else {
        return Some(site);
    };
    let kept: BTreeMap<&ViewKey, &CameraPose> = old
        .cameras
        .iter()
        .filter(|(v, _)| missing.contains(&&v.camera))
        .collect();
    if kept.is_empty() {
        return Some(site);
    }
    let kept_cams: BTreeSet<&CameraKey> = kept.keys().map(|v| &v.camera).collect();
    site.cameras.retain(|v, _| !kept_cams.contains(&v.camera));
    site.cameras
        .extend(kept.into_iter().map(|(v, p)| (v.clone(), p.clone())));
    regrid(&mut site);
    Some(site)
}

/// One camera's pose from its analysis and where the solver put it.
fn pose_of(a: &CameraAnalysis, placement: Option<Placement>, index: usize) -> CameraPose {
    let (xy, yaw_deg) = match placement {
        Some(p) => (
            p.position,
            Estimate {
                value: p.yaw.to_degrees(),
                cov: p.yaw_var * (180.0 / std::f32::consts::PI).powi(2),
                source: yaw_source(p.heading),
            },
        ),
        None => {
            let var = UNLINKED_SIGMA_M * UNLINKED_SIGMA_M;
            (
                Estimate {
                    value: [UNLINKED_SPACING_M * index as f32, 0.0],
                    cov: [[var, 0.0], [0.0, var]],
                    source: camdeck_geo::Source::Default,
                },
                default_estimate(0.0, 45.0),
            )
        }
    };
    CameraPose {
        xy,
        height_m: a.height_m,
        yaw_deg,
        tilt_deg: a.tilt_deg,
        hfov_deg: a.hfov_deg,
        distortion: [0.0; 2],
    }
}

/// Records the owner's answer as an edit, so it survives every later rebuild.
fn apply_confirmed(site: &mut SiteFile, c: &Confirmed) {
    match &c.question {
        Question::CameraHeight { cam, .. } => {
            set_camera_edit(site, cam, OwnerEdit::CameraHeight(c.value))
        }
        Question::CameraHeading { cam, .. } => {
            set_camera_edit(site, cam, OwnerEdit::CameraYaw(c.value))
        }
        Question::KnownDistance { a, b, .. } => {
            if let Some((view, edit)) = distance_edit(site, a, b, c.value) {
                site.set_edit(view, edit);
            }
        }
    }
}

/// Sets `edit` on every view of `cam`, once it is cleaned.
fn set_camera_edit(site: &mut SiteFile, cam: &CameraKey, edit: OwnerEdit) {
    let Some(edit) = clean_edit(edit) else {
        return;
    };
    for view in views_of(site, cam) {
        site.set_edit(view, edit);
    }
}

#[cfg(test)]
mod mount_tests;
#[cfg(test)]
mod tests;
