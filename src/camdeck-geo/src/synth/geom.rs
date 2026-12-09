//! Plane geometry shared by the synthetic yard: polygons, frames and the walking route.

use core::f32::consts::PI;

/// A closed polygon on the ground, e.g. a parked car.
#[derive(Clone, Debug, PartialEq)]
pub struct Polygon {
    /// Corners in order, metres in the world frame.
    pub points: Vec<[f32; 2]>,
}

impl Polygon {
    /// Whether `p` lies inside (even-odd rule).
    pub fn contains(&self, p: [f32; 2]) -> bool {
        let next = self.points.iter().cycle().skip(1);
        let mut inside = false;
        for (a, b) in self.points.iter().zip(next) {
            if (a[1] > p[1]) != (b[1] > p[1])
                && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0]
            {
                inside = !inside;
            }
        }
        inside
    }

    /// Whether the straight line of sight from `a` to `b` is cut by the polygon.
    pub fn blocks(&self, a: [f32; 2], b: [f32; 2]) -> bool {
        if self.contains(a) || self.contains(b) {
            return true;
        }
        let next = self.points.iter().cycle().skip(1);
        self.points
            .iter()
            .zip(next)
            .any(|(c, d)| segments_cross(a, b, *c, *d))
    }
}

/// Twice the signed area of the triangle `o`, `a`, `b`.
fn cross(o: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
}

/// Whether segments `p1 p2` and `p3 p4` properly cross.
fn segments_cross(p1: [f32; 2], p2: [f32; 2], p3: [f32; 2], p4: [f32; 2]) -> bool {
    let (d1, d2) = (cross(p3, p4, p1), cross(p3, p4, p2));
    let (d3, d4) = (cross(p1, p2, p3), cross(p1, p2, p4));
    (d1 > 0.0) != (d2 > 0.0) && (d3 > 0.0) != (d4 > 0.0)
}

/// Unit vector of a heading (0 along +y, clockwise positive).
pub(super) fn forward(yaw: f32) -> [f32; 2] {
    [yaw.sin(), yaw.cos()]
}

/// Unit vector to the right of a heading.
pub(super) fn right(yaw: f32) -> [f32; 2] {
    [yaw.cos(), -yaw.sin()]
}

/// `pos + dir * len`.
pub(super) fn offset(pos: [f32; 2], dir: [f32; 2], len: f32) -> [f32; 2] {
    [pos[0] + dir[0] * len, pos[1] + dir[1] * len]
}

/// Ground frame of a camera at `pos` with heading `yaw`: +y ahead of it, +x to its right.
pub(super) fn to_local(pos: [f32; 2], yaw: f32, p: [f32; 2]) -> [f32; 2] {
    let d = [p[0] - pos[0], p[1] - pos[1]];
    let (s, c) = yaw.sin_cos();
    [d[0] * c - d[1] * s, d[0] * s + d[1] * c]
}

/// Angle wrapped into `(-pi, pi]`.
pub(super) fn wrap(a: f32) -> f32 {
    let w = (a + PI).rem_euclid(2.0 * PI) - PI;
    if w <= -PI { PI } else { w }
}

/// Length of a polyline in metres.
pub(super) fn route_length(route: &[[f32; 2]]) -> f32 {
    route
        .windows(2)
        .map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]))
        .sum()
}

/// Point and heading `s` metres along a polyline (clamped to its ends).
pub(super) fn route_at(route: &[[f32; 2]], s: f32) -> ([f32; 2], f32) {
    let mut left = s.max(0.0);
    let mut last = ([0.0, 0.0], 0.0);
    for w in route.windows(2) {
        let (dx, dy) = (w[1][0] - w[0][0], w[1][1] - w[0][1]);
        let len = dx.hypot(dy);
        let heading = dx.atan2(dy);
        last = (w[1], heading);
        if left <= len {
            let f = if len > 0.0 { left / len } else { 0.0 };
            return ([w[0][0] + dx * f, w[0][1] + dy * f], heading);
        }
        left -= len;
    }
    last
}
