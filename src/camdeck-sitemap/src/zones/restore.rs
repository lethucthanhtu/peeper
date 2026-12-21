//! Saving, loading and forgetting what a [`ZoneLearner`] learned.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::time::Instant;

use super::{Learned, MAX_VIEWS, MAX_ZONES_PER_VIEW, Zone, ZoneId, ZoneLearner};
use crate::key::{CameraKey, ViewKey};

impl ZoneLearner {
    /// The learned zones of every view, for storage.
    pub fn export(&self) -> BTreeMap<ViewKey, Vec<Zone>> {
        self.views
            .iter()
            .filter(|(_, l)| !l.zones.is_empty())
            .map(|(k, l)| (k.clone(), l.zones.clone()))
            .collect()
    }

    /// Replace everything with stored `views`, as seen at `now`.
    ///
    /// At most [`MAX_VIEWS`] views of [`MAX_ZONES_PER_VIEW`] zones are taken, in key order. A zone
    /// with a non-finite centre or an id already taken is skipped. New zones get ids above the
    /// highest restored one. The old zones are not reported as forgotten: the caller replaces
    /// what it keeps about them in the same step. Returns the ids of the zones that were kept.
    pub fn restore(
        &mut self,
        views: &BTreeMap<ViewKey, Vec<Zone>>,
        now: Instant,
    ) -> BTreeSet<ZoneId> {
        self.views.clear();
        self.owner.clear();
        self.forgotten.clear();
        self.next = 0;
        for (key, zones) in views {
            if self.views.len() >= MAX_VIEWS {
                break;
            }
            let mut kept = Vec::new();
            for z in zones.iter().take(MAX_ZONES_PER_VIEW) {
                if !z.centre.iter().all(|v| v.is_finite()) || self.owner.contains_key(&z.id) {
                    continue;
                }
                self.owner.insert(z.id, key.clone());
                self.next = self.next.max(z.id.0.saturating_add(1));
                kept.push(z.clone());
            }
            if !kept.is_empty() {
                self.views.insert(
                    key.clone(),
                    Learned {
                        zones: kept,
                        seen: now,
                    },
                );
            }
        }
        self.owner.keys().copied().collect()
    }

    /// Forget every view of `camera`. The ids of the dropped zones wait in
    /// [`ZoneLearner::take_forgotten`]. Returns whether anything was dropped.
    pub fn forget_camera(&mut self, camera: &CameraKey) -> bool {
        let doomed: HashSet<ViewKey> = self
            .views
            .keys()
            .filter(|k| k.camera == *camera)
            .cloned()
            .collect();
        for k in &doomed {
            self.forget_view(k);
        }
        !doomed.is_empty()
    }
}
