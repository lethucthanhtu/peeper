//! Writing the guesses into the spatial section: from the build (position and pictures), and
//! from the view (adding the sketch on a copy of the map).

use std::collections::BTreeMap;

use serde_json::Map;

use super::{Cues, Guess, SketchCue, guess, with_sketch};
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
/// section. A camera without cues keeps the estimate carried from the last build. Owner facts
/// are not touched: they win over the estimate when read.
pub fn fill(site: &mut SiteFile, cues: &BTreeMap<CameraKey, Cues>) {
    let Some(mut spatial) = site.spatial.take() else {
        return;
    };
    for (camera, pose) in homes(site) {
        if let Some(cue) = cues.get(camera) {
            let found = guess(&spatial, &pose.xy, *cue);
            put(&mut spatial, camera, pose, found);
        }
    }
    site.spatial = Some(spatial);
}

/// Add the sketch to the estimates, for showing: a camera with no estimate gets the one its
/// position gives, then the sketch is added to every camera the owner has not answered for. It
/// is meant for a copy of the map: the sketch changes without a build, so it is never saved.
pub fn apply_sketch(site: &mut SiteFile, sketch: &BTreeMap<CameraKey, SketchCue>) {
    let Some(mut spatial) = site.spatial.take() else {
        return;
    };
    for (camera, pose) in homes(site) {
        if spatial.mount_facts.contains_key(camera) {
            continue;
        }
        if !spatial.mounts.contains_key(camera) {
            let by_position = guess(&spatial, &pose.xy, Cues::default());
            put(&mut spatial, camera, pose, by_position);
        }
        if let Some(both) = with_sketch(spatial.mounts.get(camera), sketch.get(camera).copied()) {
            put(&mut spatial, camera, pose, both);
        }
    }
    site.spatial = Some(spatial);
}
