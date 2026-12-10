//! The yard: three to five cameras along a bending route, one parked obstacle, and the truth.

use super::geom::{Polygon, forward, offset, right, route_length, wrap};
use super::rng::Rng;
use super::truth::{self, Truth};
use super::view::SEE_RANGE_M;
use crate::camera::PinholeCamera;

/// A camera of the yard: its lens and mounting, its world position and its heading in radians.
pub type YardCamera = (PinholeCamera, [f32; 2], f32);

/// Image width in pixels of every synthetic camera.
const IMAGE_W: f32 = 1280.0;
/// Image height in pixels of every synthetic camera.
const IMAGE_H: f32 = 720.0;
/// Stream tag mixed into the seed of the layout generator.
const LAYOUT_STREAM: u64 = 0x59A2_D001;
/// Metres of route that cameras 0 and 1 both see.
const OVERLAP_M: f32 = 6.0;
/// Range of the blind gap between later cameras along the route, in metres.
const GAP_M: (f32, f32) = (4.0, 8.0);
/// Metres the route continues beyond the last camera.
const TAIL_M: f32 = 22.0;
/// Bend of the route at camera 1 in degrees (small, to keep an overlap), then at the others.
const FIRST_BEND_DEG: (f32, f32) = (8.0, 20.0);
const BEND_DEG: (f32, f32) = (20.0, 55.0);

/// A deterministic synthetic site.
///
/// Camera 0 is at the origin looking along +y; later cameras follow the route. A walker's route
/// is [`Yard::route`], seen by cameras 0 and 1 together, then with blind gaps in between the rest.
#[derive(Clone, Debug, PartialEq)]
pub struct Yard {
    /// Seed the yard was built from.
    pub seed: u64,
    /// Lens, world position and heading (radians, 0 along +y, clockwise positive) per camera.
    pub cameras: Vec<YardCamera>,
    /// Things that hide the ground behind them, e.g. a parked car.
    pub obstacles: Vec<Polygon>,
    /// The path walkers follow: world points joined by straight legs, one camera at each corner.
    pub route: Vec<[f32; 2]>,
    /// What the cameras can and cannot see, for scoring.
    pub truth: Truth,
}

/// Builds the yard for `seed`; the same seed always gives the same yard.
pub fn yard(seed: u64) -> Yard {
    let mut rng = Rng::new(seed ^ LAYOUT_STREAM);
    let count = 3 + rng.below(3);
    let lenses: Vec<PinholeCamera> = (0..count).map(|_| lens(&mut rng)).collect();
    let depths: Vec<(f32, f32)> = lenses.iter().map(cone_depth).collect();

    let mut route = vec![[0.0, 0.0]];
    let mut headings = vec![0.0_f32];
    for i in 0..count - 1 {
        let gap = if i == 0 {
            -OVERLAP_M
        } else {
            rng.range(GAP_M.0, GAP_M.1)
        };
        let len = depths[i].1 + gap - depths[i + 1].0;
        route.push(offset(route[i], forward(headings[i]), len));
        let (lo, hi) = if i == 0 { FIRST_BEND_DEG } else { BEND_DEG };
        let bend = rng.sign() * rng.range(lo, hi).to_radians();
        headings.push(wrap(headings[i] + bend));
    }
    route.push(offset(
        route[count - 1],
        forward(headings[count - 1]),
        TAIL_M,
    ));

    let cameras: Vec<YardCamera> = (0..count)
        .map(|i| (lenses[i], route[i], headings[i]))
        .collect();
    let side = rng.sign();
    let obstacles = vec![parked_car(&cameras[1], depths[1].0, side)];
    let truth = truth::compute(&cameras, &obstacles, &route);
    debug_assert!(route_length(&route) > 0.0);
    Yard {
        seed,
        cameras,
        obstacles,
        route,
        truth,
    }
}

/// A camera lens and mounting with seeded variation; roll is zero and the principal point is the
/// image centre.
pub(super) fn lens(rng: &mut Rng) -> PinholeCamera {
    PinholeCamera {
        f_px: rng.range(850.0, 1000.0),
        cx: IMAGE_W / 2.0,
        cy: IMAGE_H / 2.0,
        k1: rng.range(-0.04, 0.0),
        k2: 0.0,
        height_m: rng.range(2.8, 3.6),
        tilt_rad: rng.range(24.0, 34.0).to_radians(),
        roll_rad: 0.0,
    }
}

/// Nearest and farthest ground distance straight ahead that a camera sees, in metres.
pub(super) fn cone_depth(cam: &PinholeCamera) -> (f32, f32) {
    let near = cam
        .image_to_ground([cam.cx, 2.0 * cam.cy])
        .map_or(0.0, |g| g[1]);
    let far = cam
        .image_to_ground([cam.cx, 0.0])
        .map_or(SEE_RANGE_M, |g| g[1].min(SEE_RANGE_M));
    (near, far)
}

/// A 4 m by 1.8 m car beside the camera's view axis, 8 m past the near edge of its cone.
fn parked_car(entry: &YardCamera, near_m: f32, side: f32) -> Polygon {
    let (_, pos, yaw) = entry;
    let centre = offset(
        offset(*pos, forward(*yaw), near_m + 8.0),
        right(*yaw),
        side * 4.5,
    );
    let (f, r) = (forward(*yaw), right(*yaw));
    let corner = |along: f32, across: f32| offset(offset(centre, f, along), r, across);
    Polygon {
        points: vec![
            corner(2.0, 0.9),
            corner(2.0, -0.9),
            corner(-2.0, -0.9),
            corner(-2.0, 0.9),
        ],
    }
}
