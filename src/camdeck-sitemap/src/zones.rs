//! Entry and exit zones learned online from where tracks start and end in a camera view.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::key::ViewKey;
use crate::tracker::TrackEvent;

/// Radius of a zone in normalised image units.
pub const ZONE_RADIUS: f32 = 0.1;
/// Most zones kept per view; beyond it a point joins the nearest zone.
pub const MAX_ZONES_PER_VIEW: usize = 12;

/// Identifier of one learned zone, unique across all views of one [`ZoneLearner`].
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug, Serialize, Deserialize)]
pub struct ZoneId(pub u32);

/// Whether tracks start in a zone, end in it, or both (a door people use in both directions).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum ZoneKind {
    /// Tracks start here.
    Entry,
    /// Tracks end here.
    Exit,
    /// Tracks both start and end here.
    Both,
}

/// One learned zone in normalised image coordinates.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Zone {
    /// Stable id.
    pub id: ZoneId,
    /// Running-mean centre, `[x, y]` in 0..1.
    pub centre: [f32; 2],
    /// Cluster radius in the same units.
    pub radius: f32,
    /// Entry, exit or both.
    pub kind: ZoneKind,
    /// How many track starts and ends fell in this zone.
    pub count: u32,
}

/// Learns zones per view by online leader clustering of track starts and ends.
#[derive(Default)]
pub struct ZoneLearner {
    views: HashMap<ViewKey, Vec<Zone>>,
    owner: HashMap<ZoneId, ViewKey>,
    next: u32,
}

impl ZoneLearner {
    /// An empty learner.
    pub fn new() -> Self {
        Self::default()
    }

    /// Feed one track event of `view`. Returns the zone it fell into, `None` for a non-finite
    /// point. A point joins the nearest zone within [`ZONE_RADIUS`] and moves its centre as a
    /// running mean; otherwise it starts a new zone (or joins the nearest when the view is full).
    pub fn observe(&mut self, view: &ViewKey, ev: &TrackEvent) -> Option<ZoneId> {
        let (at, kind) = match ev {
            TrackEvent::Started { at, .. } => (*at, ZoneKind::Entry),
            TrackEvent::Ended { at, .. } => (*at, ZoneKind::Exit),
        };
        if !at.iter().all(|v| v.is_finite()) {
            return None;
        }
        let zones = self.views.entry(view.clone()).or_default();
        let nearest = zones
            .iter()
            .enumerate()
            .map(|(i, z)| (i, (z.centre[0] - at[0]).hypot(z.centre[1] - at[1])))
            .min_by(|a, b| a.1.total_cmp(&b.1));
        let full = zones.len() >= MAX_ZONES_PER_VIEW;
        match nearest {
            Some((i, d)) if d <= ZONE_RADIUS || full => {
                let z = &mut zones[i];
                let n = z.count as f32 + 1.0;
                z.centre[0] += (at[0] - z.centre[0]) / n;
                z.centre[1] += (at[1] - z.centre[1]) / n;
                z.count = z.count.saturating_add(1);
                if z.kind != kind {
                    z.kind = ZoneKind::Both;
                }
                Some(z.id)
            }
            _ => {
                let id = ZoneId(self.next);
                self.next += 1;
                zones.push(Zone {
                    id,
                    centre: at,
                    radius: ZONE_RADIUS,
                    kind,
                    count: 1,
                });
                self.owner.insert(id, view.clone());
                Some(id)
            }
        }
    }

    /// The zones learned for `view`, empty when none.
    pub fn zones(&self, view: &ViewKey) -> &[Zone] {
        self.views.get(view).map(Vec::as_slice).unwrap_or(&[])
    }

    /// The view a zone belongs to.
    pub fn view_of(&self, zone: ZoneId) -> Option<&ViewKey> {
        self.owner.get(&zone)
    }
}

#[cfg(test)]
mod tests;
