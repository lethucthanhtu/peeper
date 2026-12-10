//! Areas on the built map (ADR-0070): each area's zone around its placed cameras, and area
//! suggestions for unassigned cameras that sit close together.
//!
//! Both are computed from the site file on every frame and never saved: the areas stay in the
//! config and the geometry stays in the site file.

use std::collections::HashMap;

use camdeck_config::areas::{
    AreaSuggestion, MAX_AREA_NAME_CHARS, SuggestionReason, clean_area_name,
};
use camdeck_core::ids::DeviceId;
use camdeck_geo::Source;
use camdeck_sitemap::CameraKey;
use camdeck_sitemap::model::SiteFile;

use super::key_of;
use crate::state::AppState;

/// Space around the outermost cameras of a zone, in site units (metres on a scaled map).
pub const ZONE_PAD: f32 = 2.0;
/// Two unassigned cameras closer than this are suggested as one area.
pub const NEAR: f32 = 8.0;

/// One area drawn on the built map.
#[derive(Clone, Debug, PartialEq)]
pub struct Zone {
    /// The area's config id.
    pub area_id: String,
    /// The area's display name.
    pub name: String,
    /// Lower-left corner in site coordinates.
    pub min: [f32; 2],
    /// Upper-right corner in site coordinates.
    pub max: [f32; 2],
    /// How many of the area's cameras are on the map.
    pub placed: usize,
}

/// Where camera `key` sits on the map (its first view), if the build placed it.
pub fn position(site: &SiteFile, key: &CameraKey) -> Option<[f32; 2]> {
    site.cameras
        .iter()
        .find(|(view, _)| view.camera == *key)
        .map(|(_, pose)| pose.xy.value)
}

/// Where each placed camera sits (its first view), looked up once per call instead of a scan of
/// the site file per camera.
struct Placed<'a> {
    state: &'a AppState,
    at: HashMap<&'a CameraKey, [f32; 2]>,
}

impl<'a> Placed<'a> {
    /// Every camera on the map, including the unlinked ones the build put in a placeholder row.
    fn new(state: &'a AppState, site: &'a SiteFile) -> Self {
        Self::with(state, site, |_, _| true)
    }

    /// Only the cameras whose place the build worked out (or the owner set): an unlinked camera
    /// sits in a placeholder row, so its distance to the others means nothing.
    fn linked(state: &'a AppState, site: &'a SiteFile) -> Self {
        Self::with(state, site, |key, source| {
            source != Source::Default || *key == site.origin.camera
        })
    }

    fn with(
        state: &'a AppState,
        site: &'a SiteFile,
        keep: impl Fn(&CameraKey, Source) -> bool,
    ) -> Self {
        let mut at = HashMap::new();
        for (view, pose) in &site.cameras {
            if keep(&view.camera, pose.xy.source) {
                at.entry(&view.camera).or_insert(pose.xy.value);
            }
        }
        Self { state, at }
    }

    fn key(&self, id: &DeviceId) -> CameraKey {
        key_of(self.state, id)
    }

    fn of(&self, id: &DeviceId) -> Option<[f32; 2]> {
        self.at.get(&self.key(id)).copied()
    }
}

/// The zones of every area with at least one camera on the map, in the areas' saved order, and
/// the names of the areas that have none (listed beside the map instead).
pub fn zones(state: &AppState, site: &SiteFile) -> (Vec<Zone>, Vec<String>) {
    let placed = Placed::new(state, site);
    let mut drawn = Vec::new();
    let mut unplaced = Vec::new();
    for area in &state.settings.areas {
        // Linked twins share one place on the map: count each camera once.
        let mut keys: Vec<CameraKey> = area.cameras.iter().map(|id| placed.key(id)).collect();
        keys.sort();
        keys.dedup();
        let points: Vec<[f32; 2]> = keys
            .iter()
            .filter_map(|k| placed.at.get(k).copied())
            .collect();
        let Some(first) = points.first().copied() else {
            unplaced.push(area.name.clone());
            continue;
        };
        let (mut min, mut max) = (first, first);
        for p in &points {
            for i in 0..2 {
                min[i] = min[i].min(p[i]);
                max[i] = max[i].max(p[i]);
            }
        }
        drawn.push(Zone {
            area_id: area.id.clone(),
            name: area.name.clone(),
            min: [min[0] - ZONE_PAD, min[1] - ZONE_PAD],
            max: [max[0] + ZONE_PAD, max[1] + ZONE_PAD],
            placed: points.len(),
        });
    }
    (drawn, unplaced)
}

/// Groups of unassigned placed cameras that sit within [`NEAR`] of each other (single linkage).
/// Each group of two or more becomes a suggestion named by `name_for` of its first camera with
/// a name; a name already used by an area or an earlier suggestion, ignoring case and spacing,
/// gets a number ("Near Gate 2") so accepting never collides. Unlinked cameras are left out:
/// their placeholder row says nothing about distance.
pub fn suggestions(
    state: &AppState,
    site: &SiteFile,
    name_for: impl Fn(&str) -> String,
) -> Vec<AreaSuggestion> {
    let placed = Placed::linked(state, site);
    let cams: Vec<(DeviceId, [f32; 2])> = state
        .unassigned_cameras()
        .into_iter()
        .filter_map(|id| placed.of(&id).map(|p| (id, p)))
        .collect();
    let mut group: Vec<usize> = (0..cams.len()).collect();
    for i in 0..cams.len() {
        for j in (i + 1)..cams.len() {
            let (a, b) = (cams[i].1, cams[j].1);
            if (a[0] - b[0]).hypot(a[1] - b[1]) < NEAR {
                let (from, to) = (group[j], group[i]);
                for g in &mut group {
                    if *g == from {
                        *g = to;
                    }
                }
            }
        }
    }
    let mut out = Vec::new();
    for root in 0..cams.len() {
        let members: Vec<DeviceId> = (0..cams.len())
            .filter(|&k| group[k] == root)
            .map(|k| cams[k].0.clone())
            .collect();
        if members.len() < 2 {
            continue;
        }
        let Some(lead) = members
            .iter()
            .map(|id| state.display_name(id))
            .find(|n| !n.trim().is_empty())
        else {
            continue;
        };
        let Some(name) = free_name(&name_for(lead.trim()), |n| {
            state.area_name_taken(n, None)
                || out
                    .iter()
                    .any(|s: &AreaSuggestion| s.name.to_lowercase() == n.to_lowercase())
        }) else {
            continue;
        };
        out.push(AreaSuggestion {
            name,
            cameras: members,
            reason: SuggestionReason::NearOnMap,
        });
    }
    out
}

/// How many numbered names to try before giving up on a suggestion.
const MAX_NUMBER: usize = 999;

/// The cleaned `raw`, or `raw 2`, `raw 3`, ... (the base cut short so the number fits the name
/// limit): the first that is not `taken`. `taken` gets cleaned names only, so names that differ
/// in spacing compare equal; it must compare without case. `None` when every try is taken.
fn free_name(raw: &str, taken: impl Fn(&str) -> bool) -> Option<String> {
    let base = clean_area_name(raw)?;
    if !taken(&base) {
        return Some(base);
    }
    (2..=MAX_NUMBER)
        .filter_map(|n| {
            let suffix = format!(" {n}");
            let room = MAX_AREA_NAME_CHARS.saturating_sub(suffix.chars().count());
            let head: String = base.chars().take(room).collect();
            clean_area_name(&format!("{}{suffix}", head.trim_end()))
        })
        .find(|n| !taken(n))
}
