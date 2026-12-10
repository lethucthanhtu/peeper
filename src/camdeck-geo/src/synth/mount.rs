//! Yards with one extra camera mounted against a wall, in a corner or behind a fence (ADR-0071).
//!
//! [`mounted_yard`] takes the yard of a seed and adds a camera at the far end of the route,
//! looking back along it, so walkers come at it and leave under it as through a door. The walls
//! around it are thin obstacles: they hide the ground behind them from every camera and are what
//! the placement is scored against.

use core::f32::consts::{FRAC_PI_4, PI};

use super::geom::{Polygon, forward, offset, right, wrap};
use super::rng::Rng;
use super::truth;
use super::yard::{Yard, YardCamera, cone_depth, lens, yard};

/// Stream tag mixed into the seed of the mounting generator.
const MOUNT_STREAM: u64 = 0x7A11_C0DE;
/// Length of each wall in metres.
const WALL_M: f32 = 10.0;
/// Thickness of a wall or fence in metres.
const THICK_M: f32 = 0.15;
/// Gap between the camera and the wall behind it, metres.
const BEHIND_M: f32 = 0.3;
/// Distance from the camera to the wall beside it when it looks along the wall, metres.
const BESIDE_M: f32 = 0.4;
/// Length of a fence across the yard, metres, and of the gate in it where the route passes.
const FENCE_M: f32 = 24.0;
const GATE_M: f32 = 2.4;
/// Range of the blind gap between the last yard camera's view and the mounted camera's view.
const GAP_M: (f32, f32) = (4.0, 8.0);
/// Range of the unseen bend of the route in that gap, degrees.
const BEND_DEG: (f32, f32) = (20.0, 55.0);
/// Range of the angle between the wall and the view of a camera looking along it, degrees.
const ALONG_DEG: (f32, f32) = (10.0, 25.0);

/// How the extra camera of a mounted yard is mounted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mounting {
    /// Flat on a wall, looking straight out from it.
    WallOut,
    /// On a wall, looking along it: the wall fills one side of the picture.
    AlongWall,
    /// In an inside corner (90 degrees of open ground).
    InsideCorner,
    /// On an outside corner of a building (270 degrees of open ground).
    OutsideCorner,
    /// On a pole, with a fence cutting the yard between it and the camera before it.
    Fence,
}

impl Mounting {
    /// Every mounting, in report order.
    pub const ALL: [Self; 5] = [
        Self::WallOut,
        Self::AlongWall,
        Self::InsideCorner,
        Self::OutsideCorner,
        Self::Fence,
    ];

    /// A short name for reports.
    pub fn name(self) -> &'static str {
        match self {
            Self::WallOut => "flat on a wall",
            Self::AlongWall => "along a wall",
            Self::InsideCorner => "inside corner",
            Self::OutsideCorner => "outside corner",
            Self::Fence => "pole behind a fence",
        }
    }
}

/// The yard of `seed` with one more camera, the last of [`Yard::cameras`], mounted as `how`.
///
/// The route continues straight out of the last yard camera's view, bends by 20 to 55 degrees in
/// a blind gap of 4 to 8 metres, and ends under the new camera, which looks back along it. The
/// walls are added to [`Yard::obstacles`] after the yard's own obstacles.
pub fn mounted_yard(seed: u64, how: Mounting) -> Yard {
    let base = yard(seed);
    let mut rng = Rng::new(seed ^ MOUNT_STREAM);
    let lens = lens(&mut rng);
    let (_, far) = cone_depth(&lens);
    let gap = rng.range(GAP_M.0, GAP_M.1);
    let bend = rng.sign() * rng.range(BEND_DEG.0, BEND_DEG.1).to_radians();
    let side = rng.sign();
    let along = rng.range(ALONG_DEG.0, ALONG_DEG.1).to_radians();

    let mut route = base.route.clone();
    route.pop();
    let (last_lens, last_pos, last_yaw) = base.cameras[base.cameras.len() - 1];
    let (_, last_far) = cone_depth(&last_lens);
    let turn = offset(last_pos, forward(last_yaw), last_far + gap / 2.0);
    let leg = wrap(last_yaw + bend);
    let end = offset(turn, forward(leg), gap / 2.0 + far);
    route.push(turn);
    route.push(end);

    let yaw = match how {
        Mounting::AlongWall => wrap(leg + PI + side * along),
        _ => wrap(leg + PI),
    };
    let camera: YardCamera = (lens, end, yaw);
    let walls = match how {
        Mounting::Fence => fence(turn, last_yaw, leg),
        _ => walls(how, &camera, side, along),
    };

    let mut cameras = base.cameras;
    cameras.push(camera);
    let mut obstacles = base.obstacles;
    obstacles.extend(walls);
    let truth = truth::compute(&cameras, &obstacles, &route);
    Yard {
        seed,
        cameras,
        obstacles,
        route,
        truth,
    }
}

/// The walls around a camera mounted as `how` (not [`Mounting::Fence`]).
fn walls(how: Mounting, camera: &YardCamera, side: f32, along: f32) -> Vec<Polygon> {
    let (_, pos, yaw) = *camera;
    let back = offset(pos, forward(yaw), -BEHIND_M);
    match how {
        Mounting::WallOut => {
            let r = right(yaw);
            vec![slab(
                offset(back, r, -WALL_M / 2.0),
                offset(back, r, WALL_M / 2.0),
            )]
        }
        Mounting::AlongWall => {
            // The wall turns `along` away from the view on side `side`, `BESIDE_M` from the camera.
            let dir = wrap(yaw + side * along);
            let start = offset(offset(pos, right(dir), side * BESIDE_M), forward(dir), -2.0);
            vec![slab(start, offset(start, forward(dir), WALL_M))]
        }
        Mounting::InsideCorner => {
            let corner = offset(pos, forward(yaw), -2.0 * BEHIND_M);
            corner_walls(corner, yaw)
        }
        Mounting::OutsideCorner => corner_walls(back, wrap(yaw + PI)),
        Mounting::Fence => Vec::new(),
    }
}

/// Two walls from `corner` along `axis` plus and minus 45 degrees.
fn corner_walls(corner: [f32; 2], axis: f32) -> Vec<Polygon> {
    [axis - FRAC_PI_4, axis + FRAC_PI_4]
        .iter()
        .map(|&a| slab(corner, offset(corner, forward(a), WALL_M)))
        .collect()
}

/// A fence through the bend at `turn`, square to the mean of the two legs, with a gate there.
fn fence(turn: [f32; 2], before: f32, after: f32) -> Vec<Polygon> {
    let mid = before + wrap(after - before) / 2.0;
    let r = right(mid);
    let half_gate = GATE_M / 2.0;
    let half = FENCE_M / 2.0;
    vec![
        slab(offset(turn, r, half_gate), offset(turn, r, half)),
        slab(offset(turn, r, -half_gate), offset(turn, r, -half)),
    ]
}

/// A thin rectangle from `a` to `b`, [`THICK_M`] thick.
fn slab(a: [f32; 2], b: [f32; 2]) -> Polygon {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len = dx.hypot(dy).max(f32::EPSILON);
    let n = [-dy / len * THICK_M / 2.0, dx / len * THICK_M / 2.0];
    Polygon {
        points: vec![
            [a[0] + n[0], a[1] + n[1]],
            [b[0] + n[0], b[1] + n[1]],
            [b[0] - n[0], b[1] - n[1]],
            [a[0] - n[0], a[1] - n[1]],
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synth::view::{Sight, sight};

    #[test]
    fn mounted_camera_is_last_and_sees_the_route_end() {
        for how in Mounting::ALL {
            let y = mounted_yard(4, how);
            let base = yard(4);
            assert_eq!(y.cameras.len(), base.cameras.len() + 1, "{how:?}");
            let (_, pos, _) = y.cameras[y.cameras.len() - 1];
            assert_eq!(y.route.last().copied(), Some(pos), "{how:?}");
            assert!(y.obstacles.len() > base.obstacles.len(), "{how:?}");
            assert_eq!(mounted_yard(4, how), y, "deterministic");
        }
    }

    #[test]
    fn the_wall_hides_what_is_behind_the_camera() {
        let y = mounted_yard(2, Mounting::WallOut);
        let cam = &y.cameras[y.cameras.len() - 1];
        let (_, pos, yaw) = *cam;
        let behind = offset(pos, forward(yaw), -3.0);
        let wall = &y.obstacles[y.obstacles.len() - 1];
        assert!(wall.blocks(pos, behind));
        let ahead = offset(pos, forward(yaw), 8.0);
        assert!(!wall.blocks(pos, ahead));
        assert_eq!(sight(cam, ahead, &y.obstacles), Sight::Seen);
    }

    #[test]
    fn walkers_reach_the_mounted_camera() {
        for how in Mounting::ALL {
            let y = mounted_yard(1, how);
            let last = y.cameras.len() - 1;
            assert!(
                y.truth.transits.iter().any(|t| t.to == last),
                "{how:?}: no transit into the mounted camera"
            );
        }
    }
}
