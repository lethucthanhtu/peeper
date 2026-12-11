//! Where cameras are relative to the structures: the nearest wall and indoors or outdoors.

use std::collections::BTreeMap;

use super::{Mount, Side, Spatial};
use crate::key::{CameraKey, ViewKey};
use crate::model::SiteFile;
use crate::pose::CameraPose;

/// The structure outline nearest to a point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NearestWall {
    /// The [`super::Structure::id`].
    pub structure: u32,
    /// Distance to its outline, metres.
    pub distance_m: f32,
    /// The side of the outline the point is on; `None` on the line.
    pub side: Option<Side>,
}

/// Whether a camera is indoors or outdoors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placement {
    /// Inside a building.
    Inside,
    /// Outdoors.
    Outside,
    /// The map does not say: no structures, or too close to an outline to tell.
    Unknown,
}

/// The pose a camera's position is read from: its home view, else its first view.
pub(super) fn anchor_pose<'a>(
    cameras: &'a BTreeMap<ViewKey, CameraPose>,
    camera: &CameraKey,
) -> Option<&'a CameraPose> {
    // Views sort with `Home` first, so the first view of the camera is home when it has one.
    cameras
        .iter()
        .find(|(view, _)| view.camera == *camera)
        .map(|(_, pose)| pose)
}

impl Spatial {
    /// The outline nearest to `p` among the structures in effect.
    pub fn nearest_wall(&self, p: [f32; 2]) -> Option<NearestWall> {
        self.structures_in_effect()
            .filter_map(|s| {
                Some(NearestWall {
                    structure: s.id,
                    distance_m: s.distance_to(p)?,
                    side: s.side_of(p),
                })
            })
            .min_by(|a, b| a.distance_m.total_cmp(&b.distance_m))
    }

    /// Placement from the mount alone; `None` when the mount does not say.
    fn placement_by_mount(&self, camera: &CameraKey) -> Option<Placement> {
        match self.mount_of(camera) {
            Mount::Indoor => Some(Placement::Inside),
            Mount::Outdoor => Some(Placement::Outside),
            Mount::OnWall { structure, side } => {
                let on = self.structures_in_effect().find(|s| s.id == structure)?;
                Some(match on.inside_side() {
                    Some(inside) if inside == side => Placement::Inside,
                    _ => Placement::Outside,
                })
            }
            Mount::Unknown => None,
        }
    }

    /// Placement from the position against the building footprints. Too close to an outline
    /// (within its uncertainty) to tell, or with no building at all, it is unknown.
    fn placement_by_position(&self, p: [f32; 2]) -> Placement {
        let mut buildings = self
            .structures_in_effect()
            .filter(|s| s.is_closed())
            .peekable();
        if buildings.peek().is_none() {
            return Placement::Unknown;
        }
        let mut placement = Placement::Outside;
        for building in buildings {
            if building
                .distance_to(p)
                .is_none_or(|d| d <= building.uncertainty_m)
            {
                return Placement::Unknown;
            }
            if building.contains(p) {
                placement = Placement::Inside;
            }
        }
        placement
    }
}

impl SiteFile {
    /// Whether `camera` is inside or outside, from the owner's fact, else the build's mount
    /// estimate, else its position against the building footprints. A camera not on the map, or
    /// a map without a spatial section, has no placement.
    pub fn placement(&self, camera: &CameraKey) -> Placement {
        let (Some(spatial), Some(pose)) = (&self.spatial, anchor_pose(&self.cameras, camera))
        else {
            return Placement::Unknown;
        };
        spatial
            .placement_by_mount(camera)
            .unwrap_or_else(|| spatial.placement_by_position(pose.xy.value))
    }

    /// Every camera on the map known to be outdoors, so a map outline does not wrap it in with
    /// the indoor ones. A camera whose placement is unknown is not listed.
    pub fn outside_cameras(&self) -> Vec<CameraKey> {
        let mut cameras: Vec<CameraKey> = self.cameras.keys().map(|v| v.camera.clone()).collect();
        cameras.dedup();
        cameras.retain(|c| self.placement(c) == Placement::Outside);
        cameras
    }
}

#[cfg(test)]
mod tests;
