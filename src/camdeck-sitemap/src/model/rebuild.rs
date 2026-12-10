//! Carrying the owner's work over when Build map produces a new site file.

use super::site::{BlindSpotEntry, SiteFile};

/// A new blind spot takes the key of an old one when their centres are this close, metres.
const MATCH_RADIUS_M: f32 = 2.0;

impl SiteFile {
    /// The file to store after a build: `fresh` (the new poses, grid and blind spots) with this
    /// file's owner edits applied again and its blind-spot keys and names handed on.
    ///
    /// Edits for views the build did not see are kept for later. The pan reach of a camera is
    /// carried over as long as the camera is on the new map, so a build without a sweep does not
    /// forget an earlier one; so is its measured pan range. A new blind spot inherits the
    /// key and name of the nearest old one within 2 m (each old spot is used once); the others
    /// get keys nobody used before.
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
        fresh
    }
}

/// Give each new spot the key and name of the nearest unclaimed old spot, then fresh keys.
fn carry_blind_spots(old: &[BlindSpotEntry], new: &mut [BlindSpotEntry]) {
    let mut pairs: Vec<(f32, usize, usize)> = Vec::new();
    for (i, o) in old.iter().enumerate() {
        for (j, n) in new.iter().enumerate() {
            let dx = o.spot.centroid_m[0] - n.spot.centroid_m[0];
            let dy = o.spot.centroid_m[1] - n.spot.centroid_m[1];
            let distance = dx.hypot(dy);
            if distance <= MATCH_RADIUS_M {
                pairs.push((distance, i, j));
            }
        }
    }
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));

    let mut next_key = old
        .iter()
        .map(|o| o.key)
        .max()
        .unwrap_or(0)
        .saturating_add(1);
    let mut old_used = vec![false; old.len()];
    let mut claimed: Vec<Option<usize>> = vec![None; new.len()];
    for (_, i, j) in pairs {
        if !old_used[i] && claimed[j].is_none() {
            old_used[i] = true;
            claimed[j] = Some(i);
        }
    }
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
