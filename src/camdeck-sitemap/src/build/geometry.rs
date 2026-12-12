//! Merging the automatic geometry estimate into the site file's spatial section (ADR-0073).
//!
//! The app collects the cues (cut-offs, ground-mask boundaries, corners, top edges, panorama
//! edges and the camera poses they were seen from) into a [`SiteCues`] and puts it under the
//! top-level `"cues"` key of the site JSON it hands to the 3D build. The build runs
//! [`camdeck_geo::cues::estimate`] on [`SiteCues::set`] and hands the result to
//! [`merge_findings`], which writes the detected walls and buildings into `spatial`.
//!
//! # JSON shape
//!
//! `"cues"` is the [`CueSet`] object with one extra key, `"keys"`, that names each numeric
//! camera id the cues use. Every `CueSet` list may be left out (it then is empty). Cues of a
//! camera id with no entry in `"keys"` still count for the estimate, but the structure they
//! support does not record that camera in `seen_by`.
//!
//! ```json
//! {
//!   "cues": {
//!     "keys": [
//!       { "id": 1, "key": "cam-front" },
//!       { "id": 2, "key": "cam-garden" }
//!     ],
//!     "cameras": [
//!       { "id": 1, "xy": [0.0, 0.0], "xy_sigma_m": 0.1 },
//!       { "id": 2, "xy": [6.0, 1.0], "xy_sigma_m": 0.1 }
//!     ],
//!     "cutoffs": [
//!       { "camera": 1, "track": 7, "person": [3.0, 4.0], "kind": "Vanished" }
//!     ],
//!     "ground_edges": [
//!       { "camera": 1, "ends": [[0.0, 4.0], [6.0, 4.0]], "sigma_m": 0.2 }
//!     ],
//!     "corners": [
//!       { "camera": 2, "at": [6.0, 4.0], "sigma_m": 0.2 }
//!     ],
//!     "top_edges": [],
//!     "panorama": []
//!   }
//! }
//! ```
//!
//! The field layout of the lists is that of the [`camdeck_geo::cues`] types. The camera ids
//! are only meaningful inside one `"cues"` object; `"keys"` is what ties them to the
//! [`CameraKey`]s of the site file.

use camdeck_geo::cues::{CueSet, Findings, FoundKind, FoundStructure};
use serde::{Deserialize, Serialize};

use crate::key::CameraKey;
use crate::model::{HeightRange, Mount, Provenance, Spatial, Structure, StructureKind};

/// The top-level `"cues"` value of the site JSON given to the 3D build.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SiteCues {
    /// The evidence, in the site frame.
    #[serde(flatten)]
    pub set: CueSet,
    /// Which camera each numeric id in `set` stands for.
    #[serde(default)]
    pub keys: Vec<CameraKeyId>,
}

/// One numeric camera id of a [`CueSet`] and the camera it stands for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CameraKeyId {
    /// The id the cues use.
    pub id: u32,
    /// The camera in the site file.
    pub key: CameraKey,
}

impl SiteCues {
    /// The camera a cue id stands for, when `keys` names it.
    pub fn camera(&self, id: u32) -> Option<&CameraKey> {
        camera_of(&self.keys, id)
    }
}

fn camera_of(keys: &[CameraKeyId], id: u32) -> Option<&CameraKey> {
    keys.iter().find(|k| k.id == id).map(|k| &k.key)
}

/// Puts the structures in `findings` into `previous` and returns the new section.
///
/// Every earlier [`Provenance::Detected`] structure is dropped and each found structure is
/// added as a fresh detection with a key no structure, correction or mount of `previous`
/// used. Owner structures, and the detections they replace, are left as they are, as are
/// `ground`, `mounts`, `mount_facts` and `extra`. A height the estimator could not bound
/// stays unknown. Camera ids that `keys` does not name are left out of `seen_by`.
pub fn merge_findings(
    previous: Option<Spatial>,
    findings: &Findings,
    keys: &[CameraKeyId],
) -> Spatial {
    let mut spatial = previous.unwrap_or_default();
    let mut next = next_key(&spatial);
    spatial
        .structures
        .retain(|s| s.source != Provenance::Detected);
    for found in &findings.structures {
        spatial.structures.push(detected(next, found, keys));
        next = next.saturating_add(1);
    }
    spatial
}

/// A key above every key a structure has or a correction or mount points at, so a dropped
/// detection's key is not handed on while something still refers to it. (The model's own
/// `Spatial::next_id` is private to the model.)
fn next_key(spatial: &Spatial) -> u32 {
    let structures = spatial
        .structures
        .iter()
        .flat_map(|s| [Some(s.id), s.replaces]);
    let mounts = (spatial.mount_facts.values())
        .chain(spatial.mounts.values().map(|m| &m.mount))
        .map(Mount::structure);
    structures
        .chain(mounts)
        .flatten()
        .max()
        .map_or(1, |id| id.saturating_add(1))
}

fn detected(id: u32, found: &FoundStructure, keys: &[CameraKeyId]) -> Structure {
    let mut seen_by: Vec<CameraKey> = found
        .cameras
        .iter()
        .filter_map(|&camera| camera_of(keys, camera).cloned())
        .collect();
    seen_by.sort();
    seen_by.dedup();
    Structure {
        id,
        kind: match found.kind {
            FoundKind::Wall => StructureKind::Wall,
            FoundKind::Building => StructureKind::Building,
        },
        points: found.points.clone(),
        height: HeightRange {
            min_m: found.height.min_m,
            max_m: found.height.max_m,
        },
        source: Provenance::Detected,
        confidence: found.confidence,
        uncertainty_m: found.uncertainty_m,
        replaces: None,
        seen_by,
        extra: serde_json::Map::new(),
    }
}

#[cfg(test)]
mod tests;
