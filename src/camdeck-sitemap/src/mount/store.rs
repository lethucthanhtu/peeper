//! Writing the guesses into the spatial section: from the build (position and pictures), and
//! from the view (adding the sketch on a copy of the map).

use std::collections::BTreeMap;

use camdeck_geo::{Estimate, Source};
use serde_json::Map;

use super::{ASK_BELOW, Cues, Guess, OVERRULES_WALL, SketchCue, add_sketch, guess_at, with_sketch};
use crate::key::CameraKey;
use crate::model::{Mount, MountEstimate, PoseBasis, SiteFile, Spatial};
use crate::pose::CameraPose;

/// The first view of each camera with its pose; views sort with `Home` first, so this is home.
fn homes(site: &SiteFile) -> Vec<(&CameraKey, &CameraPose)> {
    let mut homes: Vec<(&CameraKey, &CameraPose)> = Vec::new();
    for (view, pose) in &site.cameras {
        if homes.iter().all(|(camera, _)| **camera != view.camera) {
            homes.push((&view.camera, pose));
        }
    }
    homes
}

/// The position of `camera` as a guess may read it: `None` for the made-up place an unlinked
/// camera sits at (the build set no position for it), which says nothing about the buildings. The
/// origin camera is at its true place by definition.
fn place<'a>(
    site: &SiteFile,
    camera: &CameraKey,
    pose: &'a CameraPose,
) -> Option<&'a Estimate<[f32; 2]>> {
    is_placed(site, camera, pose).then_some(&pose.xy)
}

/// Whether the build really placed `camera`: false for the made-up place of an unlinked camera
/// (position set by no measurement, only to give it a spot on the map). A question must not be
/// asked just because such a place is uncertain.
pub fn is_placed(site: &SiteFile, camera: &CameraKey, pose: &CameraPose) -> bool {
    pose.xy.source != Source::Default || *camera == site.origin.camera
}

/// A stored estimate that names a wall.
fn on_wall(stored: Option<&MountEstimate>) -> bool {
    stored.is_some_and(|m| m.mount.structure().is_some())
}

/// Keeps `guess` as the estimate of `camera`, or drops the estimate when nothing leans. Height
/// and tilt of a new estimate come from `pose`; an existing estimate keeps its own.
fn put(spatial: &mut Spatial, camera: &CameraKey, pose: &CameraPose, guess: Guess) {
    if guess.mount == Mount::Unknown {
        spatial.mounts.remove(camera);
        return;
    }
    let entry = spatial
        .mounts
        .entry(camera.clone())
        .or_insert_with(|| MountEstimate {
            height_m: pose.height_m,
            tilt_deg: pose.tilt_deg,
            mount: Mount::Unknown,
            confidence: 0.0,
            basis: PoseBasis::of(pose),
            extra: Map::new(),
        });
    entry.mount = guess.mount;
    entry.confidence = guess.confidence;
    entry.basis = PoseBasis::of(pose);
}

/// Store the guess of every camera with `cues` (the cameras the build measured) in the spatial
/// section. A camera without cues keeps the estimate carried from the last build, and so does one
/// carried on a wall unless the cues are nearly sure. An unlinked camera is read from its
/// pictures alone. Owner facts are not touched: they win over the estimate when read.
/// A 2D map gets no estimates, also when it holds owner facts.
pub fn fill(site: &mut SiteFile, cues: &BTreeMap<CameraKey, Cues>) {
    let Some(mut spatial) = site.spatial.take_if(|s| !s.only_mount_facts()) else {
        return;
    };
    for (camera, pose) in homes(site) {
        let Some(cue) = cues.get(camera) else {
            continue;
        };
        let found = guess_at(&spatial, place(site, camera, pose), *cue);
        if on_wall(spatial.mounts.get(camera)) && found.confidence < OVERRULES_WALL {
            continue;
        }
        put(&mut spatial, camera, pose, found);
    }
    site.spatial = Some(spatial);
}

/// Add the sketch to the estimates, for showing: a camera with no estimate gets the one its
/// position gives, then the sketch is added to every camera the owner has not answered for. A
/// weak estimate on a wall holds no lean from the position, so the position and the sketch are
/// read afresh and replace it when they settle the camera. An estimate made where the camera no
/// longer stands counts as none. It is meant for a copy of the map:
/// the sketch changes without a build, so it is never saved.
/// Like [`fill`], it leaves a 2D map as it is.
pub fn apply_sketch(site: &mut SiteFile, sketch: &BTreeMap<CameraKey, SketchCue>) {
    let Some(mut spatial) = site.spatial.take_if(|s| !s.only_mount_facts()) else {
        return;
    };
    for (camera, pose) in homes(site) {
        if spatial.mount_facts.contains_key(camera) {
            continue;
        }
        let cue = sketch.get(camera).copied();
        // An estimate made where the camera no longer stands (moved since the build, or now at a
        // placeholder) is stale: the camera is read afresh as if it had none.
        let stored = spatial
            .mounts
            .get(camera)
            .filter(|m| !m.basis.drifted(Some(pose)));
        // Read only where it is used: most cameras keep their stored estimate.
        let by_position = |spatial| guess_at(spatial, place(site, camera, pose), Cues::default());
        let settled = if stored.is_none() {
            let found = by_position(&spatial);
            spatial.mounts.remove(camera);
            put(&mut spatial, camera, pose, found);
            with_sketch(spatial.mounts.get(camera), cue)
        } else if on_wall(stored) && stored.is_some_and(|m| m.confidence < ASK_BELOW) {
            add_sketch(Some(by_position(&spatial)), cue).filter(|g| g.confidence >= ASK_BELOW)
        } else {
            with_sketch(stored, cue)
        };
        if let Some(both) = settled {
            put(&mut spatial, camera, pose, both);
        }
    }
    site.spatial = Some(spatial);
}
