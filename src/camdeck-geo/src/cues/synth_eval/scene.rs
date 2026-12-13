//! The yard seen as obstacles: what stands between a camera and a point, by height.

use super::geom::{V2, crossing, inside};
use crate::synth::{OccluderKind, Yard3d};

/// An opaque object that blocks a line of sight below its top.
pub(super) struct Obstacle {
    /// Structure or occluder id.
    pub id: u32,
    /// Outline in site metres.
    pub points: Vec<V2>,
    /// Closed ring (building, foliage, solid) or open line (wall).
    pub closed: bool,
    /// Height of the top, metres.
    pub top_m: f32,
}

impl Obstacle {
    fn edges(&self) -> impl Iterator<Item = (V2, V2)> + '_ {
        let n = self.points.len();
        let count = if self.closed { n } else { n.saturating_sub(1) };
        (0..count).map(move |i| (self.points[i], self.points[(i + 1) % n]))
    }

    /// Fraction along `from -> to` where the line first meets the obstacle; 0 when it starts
    /// inside.
    fn first_hit(&self, from: V2, to: V2) -> Option<f32> {
        if self.closed && inside(&self.points, from) {
            return Some(0.0);
        }
        self.edges()
            .filter_map(|(a, b)| crossing(from, to, a, b))
            .min_by(f32::total_cmp)
    }

    /// Whether the line from a lens at `from` (height `from_z`) to a point at `to` (height
    /// `to_z`) passes through the obstacle below its top.
    pub(super) fn blocks(&self, from: V2, from_z: f32, to: V2, to_z: f32) -> bool {
        self.first_hit(from, to).is_some_and(|t| {
            let z = from_z + (to_z - from_z) * t;
            z < self.top_m
        })
    }
}

/// Obstacles and cameras of one yard.
pub(super) struct Scene<'a> {
    /// The truth.
    pub y: &'a Yard3d,
    /// Structures, solid and foliage occluders. The moving object is transient and not included.
    pub obstacles: Vec<Obstacle>,
}

impl<'a> Scene<'a> {
    /// Collects the obstacles of `y`.
    pub(super) fn new(y: &'a Yard3d) -> Self {
        let structures = y.structures.iter().map(|s| Obstacle {
            id: s.id,
            points: s.points.clone(),
            closed: s.building,
            top_m: s.height_m[1],
        });
        let occluders = y
            .occluders
            .iter()
            .filter(|o| o.kind != OccluderKind::MovingObject)
            .map(|o| Obstacle {
                id: o.id,
                points: o.footprint.points.clone(),
                closed: true,
                top_m: o.height_m[1],
            });
        Self {
            y,
            obstacles: structures.chain(occluders).collect(),
        }
    }

    /// Indices of the site's cameras: every camera except the indoor supplemental one. The index
    /// is also the cue id.
    pub(super) fn cameras(&self) -> Vec<usize> {
        (0..self.y.cameras.len())
            .filter(|&i| self.y.cameras[i].yard_camera_index.is_some())
            .collect()
    }

    /// Position and lens height of camera `i`.
    pub(super) fn lens(&self, i: usize) -> (V2, f32) {
        let c = &self.y.cameras[i];
        (c.camera.1, c.height_m)
    }

    /// Whether camera `i` has a clear line to a point at `to` and height `to_z`, ignoring the
    /// obstacle `except` (the structure the point belongs to).
    pub(super) fn clear(&self, i: usize, to: V2, to_z: f32, except: Option<u32>) -> bool {
        let (pos, h) = self.lens(i);
        !self
            .obstacles
            .iter()
            .filter(|o| Some(o.id) != except)
            .any(|o| o.blocks(pos, h, to, to_z))
    }
}
