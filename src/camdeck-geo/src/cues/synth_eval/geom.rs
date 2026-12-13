//! Small plane-geometry helpers in the site frame (+x east, +y north, bearings clockwise from +y).
//!
//! The synth module keeps its own helpers private, so these are written again here. The yaw
//! convention is the synth one: a camera heading `yaw` looks along `[sin, cos]`, its right is
//! `[cos, -sin]`, and the camera ground frame is `+x` right, `+y` ahead.

/// A point or vector on the ground, metres.
pub(super) type V2 = [f32; 2];

/// Farthest distance at which a camera still reads a structure, metres.
pub(super) const SEE_RANGE_M: f32 = 35.0;

/// `a - b`.
pub(super) fn sub(a: V2, b: V2) -> V2 {
    [a[0] - b[0], a[1] - b[1]]
}

/// Distance between two points.
pub(super) fn dist(a: V2, b: V2) -> f32 {
    let d = sub(a, b);
    d[0].hypot(d[1])
}

/// The point `t` of the way from `a` to `b`.
pub(super) fn lerp(a: V2, b: V2, t: f32) -> V2 {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}

/// Site bearing from `from` to `to`, radians clockwise from +y.
pub(super) fn bearing(from: V2, to: V2) -> f32 {
    let d = sub(to, from);
    d[0].atan2(d[1])
}

/// Camera ground frame point to the site frame; the inverse of [`to_local`].
pub(super) fn to_world(pos: V2, yaw: f32, local: V2) -> V2 {
    let (s, c) = yaw.sin_cos();
    [
        pos[0] + local[0] * c + local[1] * s,
        pos[1] - local[0] * s + local[1] * c,
    ]
}

/// Cross product of the 2D vectors `a` and `b`.
fn cross(a: V2, b: V2) -> f32 {
    a[0] * b[1] - a[1] * b[0]
}

/// Where the segment `p -> q` crosses the segment `a -> b`: the fraction along `p -> q`, when
/// they cross.
pub(super) fn crossing(p: V2, q: V2, a: V2, b: V2) -> Option<f32> {
    let (r, s) = (sub(q, p), sub(b, a));
    let denom = cross(r, s);
    if denom.abs() < 1e-9 {
        return None;
    }
    let ap = sub(a, p);
    let t = cross(ap, s) / denom;
    let u = cross(ap, r) / denom;
    ((0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u)).then_some(t)
}

/// The point on the segment `a -> b` nearest to `p`.
pub(super) fn nearest_on_segment(a: V2, b: V2, p: V2) -> V2 {
    let ab = sub(b, a);
    let len2 = ab[0] * ab[0] + ab[1] * ab[1];
    if len2 <= f32::EPSILON {
        return a;
    }
    let t = ((p[0] - a[0]) * ab[0] + (p[1] - a[1]) * ab[1]) / len2;
    lerp(a, b, t.clamp(0.0, 1.0))
}

/// Whether `p` lies inside the closed polygon `ring` (even-odd rule).
pub(super) fn inside(ring: &[V2], p: V2) -> bool {
    let mut inside = false;
    for (i, a) in ring.iter().enumerate() {
        let b = ring[(i + 1) % ring.len()];
        if (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0]
        {
            inside = !inside;
        }
    }
    inside
}
