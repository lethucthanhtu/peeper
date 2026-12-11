//! Carrying the owner's work over when Build map produces a new site file.

use super::site::{BlindSpotEntry, SiteFile};
use super::spatial::carry_spatial;

/// A new blind spot or structure takes the key of an old one when their centres are this close,
/// metres.
pub(super) const MATCH_RADIUS_M: f32 = 2.0;

impl SiteFile {
    /// The file to store after a build: `fresh` (the new poses, grid and blind spots) with this
    /// file's owner edits applied again and its blind-spot keys and names handed on.
    ///
    /// Edits for views the build did not see are kept for later. The pan reach of a camera is
    /// carried over as long as the camera is on the new map, so a build without a sweep does not
    /// forget an earlier one; so is its measured pan range. A new blind spot inherits the
    /// key and name of the nearest old one within 2 m (each old spot is used once); the others
    /// get keys nobody used before. The spatial section is carried the same way (see
    /// `spatial::carry`): owner values always, detections until a camera they came from moved.
    pub fn rebuilt(&self, mut fresh: SiteFile) -> SiteFile {
        fresh.edits = self.edits.clone();
        for (camera, reach) in &self.reach {
            if fresh.cameras.keys().any(|view| view.camera == *camera) {
                fresh.reach.entry(camera.clone()).or_insert(*reach);
            }
        }
        for (camera, range) in &self.ranges {
            if fresh.cameras.keys().any(|view| view.camera == *camera) {
                fresh.ranges.entry(camera.clone()).or_insert(*range);
            }
        }
        for (view, edits) in &fresh.edits {
            if let Some(pose) = fresh.cameras.get_mut(view) {
                for edit in edits {
                    edit.apply(pose);
                }
            }
        }
        carry_blind_spots(&self.blind_spots, &mut fresh.blind_spots);
        carry_spatial(self, &mut fresh);
        fresh
    }
}

/// Give each new spot the key and name of the nearest unclaimed old spot, then fresh keys.
fn carry_blind_spots(old: &[BlindSpotEntry], new: &mut [BlindSpotEntry]) {
    let claimed = match_nearest(old.len(), new.len(), |i, j| {
        let (o, n) = (&old[i].spot.centroid_m, &new[j].spot.centroid_m);
        Some((o[0] - n[0]).hypot(o[1] - n[1]))
    });
    let mut next_key = old
        .iter()
        .map(|o| o.key)
        .max()
        .unwrap_or(0)
        .saturating_add(1);
    for (entry, from) in new.iter_mut().zip(claimed) {
        match from.and_then(|i| old.get(i)) {
            Some(o) => {
                entry.key = o.key;
                entry.name = o.name.clone();
            }
            None => {
                entry.key = next_key;
                entry.name = None;
                next_key = next_key.saturating_add(1);
            }
        }
    }
}

/// For each of `new_len` new items, the old item it continues: the nearest one within
/// [`MATCH_RADIUS_M`], closest pairs first, each old item used once. `distance(i, j)` is the
/// distance between old item `i` and new item `j`, or `None` when they cannot be the same thing.
pub(super) fn match_nearest(
    old_len: usize,
    new_len: usize,
    distance: impl Fn(usize, usize) -> Option<f32>,
) -> Vec<Option<usize>> {
    let mut pairs: Vec<(f32, usize, usize)> = Vec::new();
    for i in 0..old_len {
        for j in 0..new_len {
            if let Some(d) = distance(i, j).filter(|&d| d <= MATCH_RADIUS_M) {
                pairs.push((d, i, j));
            }
        }
    }
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));

    let mut old_used = vec![false; old_len];
    let mut claimed: Vec<Option<usize>> = vec![None; new_len];
    for (_, i, j) in pairs {
        if !old_used[i] && claimed[j].is_none() {
            old_used[i] = true;
            claimed[j] = Some(i);
        }
    }
    claimed
}
