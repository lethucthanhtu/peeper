//! The optional 2.5D part of `site.json` (ADR-0073): walls and buildings, sparse ground heights
//! and how each camera is mounted.
//!
//! Everything here is in the site frame of [`super::SiteFile`]: metres, +x east, +y north, z up.
//! Every value says where it came from ([`Provenance`]) and how sure it is. Detected values are
//! replaced by the next build; owner facts are kept and win over the estimate they correct,
//! without removing any other evidence. A file without this section is a plain 2D map, and
//! so is one whose section holds only the owner's mount facts ([`Spatial::only_mount_facts`]).

use std::collections::BTreeMap;

use camdeck_geo::Estimate;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::key::CameraKey;

mod carry;
pub mod geometry;
mod placement;

pub(super) use carry::carry_spatial;
pub use placement::{NearestWall, Placement};

/// Where a spatial value came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Provenance {
    /// Found by a build from camera evidence; replaced by the next build.
    Detected,
    /// Entered by the owner; kept across builds and never replaced by a detection.
    Owner,
}

/// What a structure is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StructureKind {
    /// A building: `points` is a closed footprint (the last point joins the first).
    Building,
    /// A standalone wall or fence: `points` is an open polyline.
    Wall,
}

/// Which side of a structure's outline a point is on, looking along the outline from each point
/// to the next. For a building, [`Structure::inside_side`] says which side is the interior.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    /// To the left of the outline's direction.
    Left,
    /// To the right of the outline's direction.
    Right,
}

/// Height of a structure above the ground. Each end is unknown until evidence bounds it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct HeightRange {
    /// Lowest height the evidence allows, metres.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_m: Option<f32>,
    /// Highest height the evidence allows, metres.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_m: Option<f32>,
}

/// A building footprint or a standalone wall.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Structure {
    /// Stable key: kept across rebuilds for a structure found again, not reused while anything
    /// refers to it.
    pub id: u32,
    /// Building or wall; decides whether `points` is closed.
    pub kind: StructureKind,
    /// Outline on the ground plane, site metres.
    pub points: Vec<[f32; 2]>,
    /// How tall it is, as far as known.
    #[serde(default)]
    pub height: HeightRange,
    /// Detected or owner-entered.
    pub source: Provenance,
    /// How sure the source is that the structure exists, `0..=1` (1 for an owner fact).
    pub confidence: f32,
    /// One standard deviation of the outline position, metres.
    pub uncertainty_m: f32,
    /// For an owner fact: the detected structure it corrects, which is then not drawn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaces: Option<u32>,
    /// The cameras whose evidence found it; when one of them moves, the detection is stale.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub seen_by: Vec<CameraKey>,
    /// Fields written by a newer version, kept so they are not lost.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// One sparse sample of the ground height.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GroundSample {
    /// Where, site metres.
    pub xy: [f32; 2],
    /// Ground height relative to the origin camera's ground point, metres.
    pub z_m: f32,
    /// One standard deviation of `z_m`, metres.
    pub uncertainty_m: f32,
    /// Detected or owner-entered.
    pub source: Provenance,
    /// The cameras whose evidence gave it; when one of them moves, the detection is stale.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub seen_by: Vec<CameraKey>,
    /// Fields written by a newer version, kept so they are not lost.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// Where a camera is mounted relative to the structures.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mount {
    /// Inside a building.
    Indoor,
    /// Outdoors, not on a known structure.
    Outdoor,
    /// On structure `structure`, on its `side`.
    OnWall {
        /// The [`Structure::id`].
        structure: u32,
        /// The side of that structure's outline the camera is on.
        side: Side,
    },
    /// Not known.
    #[default]
    Unknown,
}

impl Mount {
    /// The structure this mount is on, if any.
    pub fn structure(&self) -> Option<u32> {
        match self {
            Mount::OnWall { structure, .. } => Some(*structure),
            _ => None,
        }
    }
}

/// The camera position a detected value was derived from. When the camera's pose on the map
/// moves away from it, the value is stale (see [`super::SiteFile::rebuilt`]).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PoseBasis {
    /// Camera position on the ground plane, site metres.
    pub xy: [f32; 2],
    /// Camera heading in the site frame, degrees.
    pub yaw_deg: f32,
}

/// A build's estimate of how one camera is mounted.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MountEstimate {
    /// Lens height above the ground, metres.
    pub height_m: Estimate<f32>,
    /// Downward tilt from the horizon at the home view, degrees.
    pub tilt_deg: Estimate<f32>,
    /// Inside, outside or on a wall.
    #[serde(default)]
    pub mount: Mount,
    /// How sure the build is of `mount`, `0..=1`.
    pub confidence: f32,
    /// The pose this estimate was derived from.
    pub basis: PoseBasis,
    /// Fields written by a newer version, kept so they are not lost.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// The 2.5D section of the site file.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Spatial {
    /// Buildings and walls, detected and owner-entered.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub structures: Vec<Structure>,
    /// Sparse ground heights.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ground: Vec<GroundSample>,
    /// Detected mounting per camera.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub mounts: BTreeMap<CameraKey, MountEstimate>,
    /// Owner facts about where a camera is mounted; each wins over the camera's estimate.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub mount_facts: BTreeMap<CameraKey, Mount>,
    /// Fields written by a newer version, kept so they are not lost.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Spatial {
    /// The structures to draw: every owner fact, and every detection no owner fact replaces.
    pub fn structures_in_effect(&self) -> impl Iterator<Item = &Structure> {
        self.structures.iter().filter(|s| {
            s.source == Provenance::Owner
                || !self
                    .structures
                    .iter()
                    .any(|o| o.source == Provenance::Owner && o.replaces == Some(s.id))
        })
    }

    /// Add an owner-entered structure (its `source` becomes [`Provenance::Owner`]) and return the
    /// new key. A detection it `replaces` stays in the file as evidence but is no longer drawn.
    pub fn add_owner_structure(&mut self, mut structure: Structure) -> u32 {
        structure.id = self.next_id();
        structure.source = Provenance::Owner;
        structure.seen_by.clear();
        let id = structure.id;
        self.structures.push(structure);
        id
    }

    /// Record the owner's fact of how `camera` is mounted. The detected estimate stays.
    /// [`Mount::Unknown`] is no fact: it clears the owner's fact, so the estimate shows again.
    /// To record an answer on a map, use [`SiteFile::set_mount_fact`](super::SiteFile::set_mount_fact):
    /// it also checks that the camera is on the map.
    pub fn set_mount_fact(&mut self, camera: CameraKey, mount: Mount) {
        if mount == Mount::Unknown {
            self.mount_facts.remove(&camera);
        } else {
            self.mount_facts.insert(camera, mount);
        }
    }

    /// Whether the owner's mount facts are all this section holds. The map is then still a 2D map:
    /// an answer about one camera must not start estimates for the others.
    /// A 3D build that found nothing looks the same once it holds an answer.
    pub fn only_mount_facts(&self) -> bool {
        !self.mount_facts.is_empty()
            && self.structures.is_empty()
            && self.ground.is_empty()
            && self.mounts.is_empty()
            && self.extra.is_empty()
    }

    /// How `camera` is mounted: the owner's fact, else the build's estimate, else unknown.
    pub fn mount_of(&self, camera: &CameraKey) -> Mount {
        self.mount_facts
            .get(camera)
            .or_else(|| self.mounts.get(camera).map(|m| &m.mount))
            .cloned()
            .unwrap_or_default()
    }

    /// A key above every key a structure has or a correction or mount points at, so a dropped
    /// detection's key is not handed on while something still refers to it.
    pub(super) fn next_id(&self) -> u32 {
        let structures = self
            .structures
            .iter()
            .flat_map(|s| [Some(s.id), s.replaces]);
        let mounts = (self.mount_facts.values())
            .chain(self.mounts.values().map(|m| &m.mount))
            .map(Mount::structure);
        structures
            .chain(mounts)
            .flatten()
            .max()
            .map_or(1, |id| id.saturating_add(1))
    }

    /// The canonical key of a camera changed (twin groups): move its mount and evidence to
    /// `new`. Where `new` already has a mount, the existing one wins.
    pub fn rekey(&mut self, old: &CameraKey, new: &CameraKey) {
        if old == new {
            return;
        }
        if let Some(m) = self.mounts.remove(old) {
            self.mounts.entry(new.clone()).or_insert(m);
        }
        if let Some(m) = self.mount_facts.remove(old) {
            self.mount_facts.entry(new.clone()).or_insert(m);
        }
        let lists = self
            .structures
            .iter_mut()
            .map(|s| &mut s.seen_by)
            .chain(self.ground.iter_mut().map(|g| &mut g.seen_by));
        for seen_by in lists {
            for camera in seen_by.iter_mut().filter(|c| *c == old) {
                *camera = new.clone();
            }
            seen_by.sort();
            seen_by.dedup();
        }
    }
}

#[cfg(test)]
mod tests;
