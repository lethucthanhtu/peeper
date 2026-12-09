//! What the yard's cameras can and cannot see, computed from the geometry for scoring.

use super::WALK_SPEED_MPS;
use super::geom::{Polygon, route_at, route_length};
use super::view::{Sight, sight};
use super::yard::YardCamera;

/// Side of a ground cell in metres.
const CELL_M: f32 = 1.0;
/// Ground kept around the route when laying out cells, in metres.
const MARGIN_M: f32 = 12.0;
/// Distance between route samples in metres.
const SAMPLE_M: f32 = 0.25;
/// Half-width of the strip around a blind gap whose unseen cells belong to it, in metres.
const CORRIDOR_M: f32 = 3.0;
/// Fewest shared cells for two cameras to count as overlapping.
const MIN_OVERLAP_CELLS: usize = 4;
/// Route distance below which two sightings are one stretch, in metres.
const JOIN_M: f32 = 1e-3;

/// A stretch of the route that no camera sees between two sightings.
#[derive(Clone, Debug, PartialEq)]
pub struct BlindSpot {
    /// Cameras that see the route just before and just after the gap.
    pub between: (usize, usize),
    /// Route distance where the gap starts, in metres.
    pub from_s: f32,
    /// Route distance where the gap ends, in metres.
    pub to_s: f32,
    /// World position where the gap starts.
    pub from_pos: [f32; 2],
    /// World position where the gap ends.
    pub to_pos: [f32; 2],
    /// Time to cross it at [`WALK_SPEED_MPS`], in seconds.
    pub crossing_s: f32,
    /// Centres of the unseen ground cells along the gap.
    pub cells: Vec<[f32; 2]>,
}

/// A walker leaving one camera's view and appearing in the next, at the nominal walking speed.
#[derive(Clone, Debug, PartialEq)]
pub struct TransitTruth {
    /// Camera the walker leaves.
    pub from: usize,
    /// Camera the walker appears in.
    pub to: usize,
    /// Route distance where the walker was last seen by `from`.
    pub exit_s: f32,
    /// Route distance where the walker is first seen by `to`.
    pub entry_s: f32,
    /// World position of the exit.
    pub exit_pos: [f32; 2],
    /// World position of the entry.
    pub entry_pos: [f32; 2],
    /// Unseen time in seconds at [`WALK_SPEED_MPS`]; zero when the cones overlap.
    pub seconds: f32,
}

/// Ground truth of a yard: coverage, overlaps, blind gaps and transits along the forward route.
///
/// Cells are plain centres (metres, 1 m cells), not a grid type, so this carries no dependency
/// on the occupancy grid.
#[derive(Clone, Debug, PartialEq)]
pub struct Truth {
    /// Bounds of the cell layout: `[min_x, min_y, max_x, max_y]`.
    pub extent: [f32; 4],
    /// Side of a cell in metres.
    pub cell_m: f32,
    /// Centres of the cells at least one camera sees.
    pub visible_cells: Vec<[f32; 2]>,
    /// Centres of the cells inside a view cone but hidden behind an obstacle.
    pub shadow_cells: Vec<[f32; 2]>,
    /// Gaps in the route that no camera sees, in route order.
    pub blind_spots: Vec<BlindSpot>,
    /// Hand-offs between cameras along the route, in route order.
    pub transits: Vec<TransitTruth>,
    /// Pairs of cameras `(a, b)`, `a < b`, that see common ground.
    pub overlaps: Vec<(usize, usize)>,
    /// Length of the route in metres.
    pub route_length_m: f32,
}

/// Cell layout around the route.
struct Grid {
    min: [f32; 2],
    nx: usize,
    ny: usize,
}

impl Grid {
    fn around(route: &[[f32; 2]]) -> Self {
        let fold = |axis: usize, pick: fn(f32, f32) -> f32, start: f32| {
            route.iter().map(|p| p[axis]).fold(start, pick)
        };
        let min = [
            (fold(0, f32::min, f32::MAX) - MARGIN_M).floor(),
            (fold(1, f32::min, f32::MAX) - MARGIN_M).floor(),
        ];
        let max = [
            fold(0, f32::max, f32::MIN) + MARGIN_M,
            fold(1, f32::max, f32::MIN) + MARGIN_M,
        ];
        let cells = |axis: usize| ((max[axis] - min[axis]) / CELL_M).ceil() as usize;
        Self {
            min,
            nx: cells(0),
            ny: cells(1),
        }
    }

    fn len(&self) -> usize {
        self.nx * self.ny
    }

    fn centre(&self, idx: usize) -> [f32; 2] {
        let (col, row) = (idx % self.nx, idx / self.nx);
        [
            self.min[0] + (col as f32 + 0.5) * CELL_M,
            self.min[1] + (row as f32 + 0.5) * CELL_M,
        ]
    }

    fn extent(&self) -> [f32; 4] {
        [
            self.min[0],
            self.min[1],
            self.min[0] + self.nx as f32 * CELL_M,
            self.min[1] + self.ny as f32 * CELL_M,
        ]
    }
}

/// One camera's unbroken sighting of the route: `(camera, first s, last s)`.
type Sighting = (usize, f32, f32);

/// Computes the truth of a yard from its cameras, obstacles and route.
pub(super) fn compute(cameras: &[YardCamera], obstacles: &[Polygon], route: &[[f32; 2]]) -> Truth {
    let grid = Grid::around(route);
    let coverage = Coverage::of(&grid, cameras, obstacles);
    let samples = route_samples(route);
    let sightings = sightings(cameras, obstacles, &samples);
    let (transits, blind_spots) = gaps(&sightings, route, &samples, &coverage.unseen);
    Truth {
        extent: grid.extent(),
        cell_m: CELL_M,
        visible_cells: coverage.visible,
        shadow_cells: coverage.shadow,
        blind_spots,
        transits,
        overlaps: coverage.overlaps,
        route_length_m: route_length(route),
    }
}

/// Cell classification of the whole layout.
struct Coverage {
    visible: Vec<[f32; 2]>,
    shadow: Vec<[f32; 2]>,
    unseen: Vec<[f32; 2]>,
    overlaps: Vec<(usize, usize)>,
}

impl Coverage {
    fn of(grid: &Grid, cameras: &[YardCamera], obstacles: &[Polygon]) -> Self {
        let mut seen_by = vec![vec![false; grid.len()]; cameras.len()];
        let (mut visible, mut shadow, mut unseen) = (Vec::new(), Vec::new(), Vec::new());
        for idx in 0..grid.len() {
            let c = grid.centre(idx);
            if obstacles.iter().any(|o| o.contains(c)) {
                continue;
            }
            let mut in_cone = false;
            for (k, cam) in cameras.iter().enumerate() {
                match sight(cam, c, obstacles) {
                    Sight::Seen => seen_by[k][idx] = true,
                    Sight::Hidden => in_cone = true,
                    Sight::Out => {}
                }
            }
            if seen_by.iter().any(|s| s[idx]) {
                visible.push(c);
            } else {
                if in_cone {
                    shadow.push(c);
                }
                unseen.push(c);
            }
        }
        let mut overlaps = Vec::new();
        for a in 0..cameras.len() {
            for b in a + 1..cameras.len() {
                let shared = seen_by[a]
                    .iter()
                    .zip(&seen_by[b])
                    .filter(|(x, y)| **x && **y)
                    .count();
                if shared >= MIN_OVERLAP_CELLS {
                    overlaps.push((a, b));
                }
            }
        }
        Self {
            visible,
            shadow,
            unseen,
            overlaps,
        }
    }
}

/// Points along the route every [`SAMPLE_M`], with their distance.
fn route_samples(route: &[[f32; 2]]) -> Vec<(f32, [f32; 2])> {
    let steps = (route_length(route) / SAMPLE_M).floor() as usize;
    (0..=steps)
        .map(|i| {
            let s = i as f32 * SAMPLE_M;
            (s, route_at(route, s).0)
        })
        .collect()
}

/// Shortest stretch of route worth calling a sighting, in metres.
const MIN_SIGHT_M: f32 = 1.5;

/// Every unbroken stretch of route (at least [`MIN_SIGHT_M`] long) each camera sees, ordered by
/// where it starts.
fn sightings(
    cameras: &[YardCamera],
    obstacles: &[Polygon],
    samples: &[(f32, [f32; 2])],
) -> Vec<Sighting> {
    let mut out = Vec::new();
    for (k, cam) in cameras.iter().enumerate() {
        let mut open: Option<f32> = None;
        let mut last = 0.0;
        for &(s, p) in samples {
            let seen = sight(cam, p, obstacles) == Sight::Seen;
            match (seen, open) {
                (true, None) => open = Some(s),
                (false, Some(from)) => {
                    out.push((k, from, last));
                    open = None;
                }
                _ => {}
            }
            last = s;
        }
        if let Some(from) = open {
            out.push((k, from, last));
        }
    }
    out.retain(|&(_, from, to)| to - from >= MIN_SIGHT_M);
    out.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
    out
}

/// Hand-offs and blind gaps found by sweeping the sightings along the route.
fn gaps(
    sightings: &[Sighting],
    route: &[[f32; 2]],
    samples: &[(f32, [f32; 2])],
    unseen: &[[f32; 2]],
) -> (Vec<TransitTruth>, Vec<BlindSpot>) {
    let (mut transits, mut spots) = (Vec::new(), Vec::new());
    // Camera and end of the sighting that reaches farthest so far.
    let mut reach: Option<(usize, f32)> = None;
    for &(cam, from, to) in sightings {
        let Some((prev, end)) = reach else {
            reach = Some((cam, to));
            continue;
        };
        let gap = from > end + JOIN_M;
        // A camera that loses and regains the route (a flicker at the cone edge, an obstacle)
        // keeps one sighting; only a change of camera is a hand-off.
        if cam == prev {
            if to > end {
                reach = Some((cam, to));
            }
            continue;
        }
        let (exit_pos, entry_pos) = (route_at(route, end).0, route_at(route, from).0);
        let seconds = (from - end).max(0.0) / WALK_SPEED_MPS;
        transits.push(TransitTruth {
            from: prev,
            to: cam,
            exit_s: end,
            entry_s: from,
            exit_pos,
            entry_pos,
            seconds,
        });
        if gap {
            spots.push(BlindSpot {
                between: (prev, cam),
                from_s: end,
                to_s: from,
                from_pos: exit_pos,
                to_pos: entry_pos,
                crossing_s: seconds,
                cells: strip_cells(unseen, samples, end, from),
            });
        }
        if to > end {
            reach = Some((cam, to));
        }
    }
    (transits, spots)
}

/// Unseen cells within [`CORRIDOR_M`] of the route between distances `from` and `to`.
fn strip_cells(
    unseen: &[[f32; 2]],
    samples: &[(f32, [f32; 2])],
    from: f32,
    to: f32,
) -> Vec<[f32; 2]> {
    let along: Vec<[f32; 2]> = samples
        .iter()
        .filter(|(s, _)| (from..=to).contains(s))
        .map(|(_, p)| *p)
        .collect();
    unseen
        .iter()
        .copied()
        .filter(|c| {
            along
                .iter()
                .any(|p| (c[0] - p[0]).hypot(c[1] - p[1]) <= CORRIDOR_M)
        })
        .collect()
}
