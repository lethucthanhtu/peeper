//! Carrying the spatial section over a rebuild: owner facts always, detections until stale.
//!
//! The rule (ADR-0073): the fresh build's detections win. An old detection the build found again
//! (same kind, centre within 2 m) hands its key on, so owner facts that point at it still do.
//! An old detection the build did not find again is kept as evidence unless it is stale: a
//! camera it came from is gone from the map, or moved more than [`MOVE_LIMIT_M`] or turned more
//! than [`TURN_LIMIT_DEG`]. Owner structures, owner ground samples and owner mount facts are
//! always kept.

use super::placement::anchor_pose;
use std::collections::BTreeMap;

use super::{GroundSample, Mount, MountEstimate, PoseBasis, Provenance, Structure, geometry};
use crate::key::CameraKey;
use crate::model::SiteFile;
use crate::model::rebuild::{MATCH_RADIUS_M, match_nearest};
use crate::pose::CameraPose;

/// A detection is stale when a camera it came from moved more than this on the map, metres.
const MOVE_LIMIT_M: f32 = 0.5;
/// ... or turned more than this, degrees.
const TURN_LIMIT_DEG: f32 = 10.0;

/// Hand `old`'s spatial section on to `fresh`, whose poses already carry the owner's edits.
pub(in crate::model) fn carry_spatial(old: &SiteFile, fresh: &mut SiteFile) {
    let Some(before) = &old.spatial else {
        return;
    };
    let now = &fresh.cameras;
    let stale = |seen_by: &[CameraKey]| {
        seen_by.iter().any(|camera| {
            anchor_pose(&old.cameras, camera)
                .is_none_or(|was| PoseBasis::of(was).drifted(anchor_pose(now, camera)))
        })
    };
    let mut after = fresh.spatial.take().unwrap_or_default();
    let renamed = carry_structures(
        &before.structures,
        before.next_id(),
        &mut after.structures,
        stale,
    );
    rename_walls(&mut after.mounts, &renamed);
    carry_ground(&before.ground, &mut after.ground, stale);
    for (camera, estimate) in &before.mounts {
        if !after.mounts.contains_key(camera) && !estimate.basis.drifted(anchor_pose(now, camera)) {
            after.mounts.insert(camera.clone(), estimate.clone());
        }
    }
    after.mount_facts.extend(before.mount_facts.clone());
    for (key, value) in &before.extra {
        after
            .extra
            .entry(key.clone())
            .or_insert_with(|| value.clone());
    }
    fresh.spatial = Some(after);
}

impl PoseBasis {
    /// The basis a value derived from `pose` would record.
    pub fn of(pose: &CameraPose) -> Self {
        Self {
            xy: pose.xy.value,
            yaw_deg: pose.yaw_deg.value,
        }
    }

    /// Whether a camera whose value came from this basis is now gone (`None`) or moved too far.
    pub(crate) fn drifted(self, now: Option<&CameraPose>) -> bool {
        let Some(now) = now else {
            return true;
        };
        let [x, y] = now.xy.value;
        let moved = (x - self.xy[0]).hypot(y - self.xy[1]);
        let turned = (now.yaw_deg.value - self.yaw_deg + 180.0).rem_euclid(360.0) - 180.0;
        moved > MOVE_LIMIT_M || turned.abs() > TURN_LIMIT_DEG
    }
}

/// Key the fresh detections (an old key where found again, else one from `next_id` up), keep the
/// old detections not found again that are not stale, and every owner structure. Returns the
/// fresh build's keys mapped to the keys they now have.
fn carry_structures(
    before: &[Structure],
    mut next_id: u32,
    after: &mut Vec<Structure>,
    stale: impl Fn(&[CameraKey]) -> bool,
) -> BTreeMap<u32, u32> {
    let (owner, detected): (Vec<&Structure>, Vec<&Structure>) =
        before.iter().partition(|s| s.source == Provenance::Owner);
    let claimed = match_nearest(detected.len(), after.len(), |i, j| {
        let (o, n) = (detected[i], &after[j]);
        if o.kind != n.kind {
            return None;
        }
        let (o, n) = (
            geometry::centroid(&o.points)?,
            geometry::centroid(&n.points)?,
        );
        Some((o[0] - n[0]).hypot(o[1] - n[1]))
    });
    let mut renamed = BTreeMap::new();
    let mut found_again = vec![false; detected.len()];
    for (s, from) in after.iter_mut().zip(claimed) {
        let was = s.id;
        if let Some(i) = from {
            found_again[i] = true;
            s.id = detected[i].id;
        } else {
            s.id = next_id;
            next_id = next_id.saturating_add(1);
        }
        renamed.insert(was, s.id);
    }
    let kept = detected
        .iter()
        .zip(found_again)
        .filter(|(s, again)| !again && !stale(&s.seen_by))
        .map(|(s, _)| *s);
    after.extend(kept.chain(owner).cloned());
    after.sort_by_key(|s| s.id);
    renamed
}

/// Point the fresh build's wall mounts at the keys its structures were given.
fn rename_walls(mounts: &mut BTreeMap<CameraKey, MountEstimate>, renamed: &BTreeMap<u32, u32>) {
    for estimate in mounts.values_mut() {
        if let Mount::OnWall { structure, .. } = &mut estimate.mount
            && let Some(&id) = renamed.get(structure)
        {
            *structure = id;
        }
    }
}

/// Keep every owner sample, and each old detected sample that is not stale and has no fresh
/// detected sample within [`MATCH_RADIUS_M`].
fn carry_ground(
    before: &[GroundSample],
    after: &mut Vec<GroundSample>,
    stale: impl Fn(&[CameraKey]) -> bool,
) {
    let measured_again = |g: &GroundSample| {
        after.iter().any(|n| {
            n.source == Provenance::Detected
                && (n.xy[0] - g.xy[0]).hypot(n.xy[1] - g.xy[1]) <= MATCH_RADIUS_M
        })
    };
    let kept: Vec<GroundSample> = before
        .iter()
        .filter(|g| g.source == Provenance::Owner || !(stale(&g.seen_by) || measured_again(g)))
        .cloned()
        .collect();
    after.extend(kept);
}
