//! Vertical vanishing point from image segments, and the tilt and roll it implies.
//!
//! Camera model (see [`PinholeCamera`]): the world vertical is the direction
//! `(sin r cos t, cos r cos t, sin t)` in normalised image coordinates `(x, y, 1)`, where `t` is
//! the tilt and `r` the roll. So the unit vanishing point `v` of the vertical lines gives
//! `t = atan2(v.z, |v.xy|)` and `r = atan2(v.x, v.y)`, with `v` signed so `v.z >= 0`.

use super::Segment;
use crate::camera::PinholeCamera;
use crate::estimate::{Estimate, Method, Source};
use crate::ransac::ransac;

/// Fewest agreeing segments that fix a vanishing point (also needed for the jackknife spread).
const MIN_INLIERS: usize = 3;
/// Segments shorter than this in normalised units (about 2 % of the focal length) are ignored.
const MIN_LENGTH: f32 = 0.02;
/// Sine of the largest angle between a segment and the direction to the vanishing point
/// (about 2.3 degrees) for the segment to count as agreeing.
const MAX_SIN_ANGLE: f32 = 0.04;
/// RANSAC rounds and seed (fixed so results are repeatable).
const RANSAC_ITERS: u32 = 300;
const RANSAC_SEED: u64 = 0x5EED_CA11_B0A7_0001;
/// Smallest reported standard deviation of tilt and roll in radians (0.1 degree).
const MIN_SIGMA_RAD: f32 = 0.001_745;
/// Jacobi sweeps for the 3x3 eigenproblem (it converges in under ten).
const JACOBI_SWEEPS: usize = 32;

/// A segment in undistorted normalised coordinates.
#[derive(Clone, Copy, Debug)]
struct Line {
    mid: [f32; 2],
    /// Unit direction.
    dir: [f32; 2],
    len: f32,
}

impl Line {
    /// Homogeneous line `(nx, ny, c)` with a unit normal, so `l . (x, y, 1)` is the signed
    /// distance of a point.
    fn homogeneous(&self) -> [f64; 3] {
        let n = [-f64::from(self.dir[1]), f64::from(self.dir[0])];
        [
            n[0],
            n[1],
            -(n[0] * f64::from(self.mid[0]) + n[1] * f64::from(self.mid[1])),
        ]
    }
}

/// Tilt and roll in radians with their variances, from segments of vertical structures.
pub(super) fn tilt_roll(
    lines: &[Segment],
    cam: &PinholeCamera,
) -> Option<(Estimate<f32>, Estimate<f32>)> {
    cam.validate().ok()?;
    let lines: Vec<Line> = lines.iter().filter_map(|s| normalise(s, cam)).collect();
    let (v, inliers) = ransac(
        &lines,
        2,
        vanishing_point,
        sin_angle_error,
        MAX_SIN_ANGLE,
        RANSAC_ITERS,
        RANSAC_SEED,
    )?;
    if inliers.len() < MIN_INLIERS {
        return None;
    }
    let agreeing: Vec<Line> = inliers.iter().map(|&i| lines[i]).collect();
    let (tilt, roll) = angles(&v);
    let (tilt_var, roll_var) = jackknife_variance(&agreeing, (tilt, roll));
    let source = Source::Auto(Method::VanishingPoint);
    Some((
        Estimate {
            value: tilt,
            cov: tilt_var,
            source,
        },
        Estimate {
            value: roll,
            cov: roll_var,
            source,
        },
    ))
}

/// Undistorts a segment and converts it to normalised coordinates; `None` when it is not finite
/// or too short.
fn normalise(s: &Segment, cam: &PinholeCamera) -> Option<Line> {
    if !s.a.iter().chain(&s.b).all(|v| v.is_finite()) {
        return None;
    }
    let to_norm = |p: [f32; 2]| {
        let u = cam.undistort(p);
        [(u[0] - cam.cx) / cam.f_px, (u[1] - cam.cy) / cam.f_px]
    };
    let (a, b) = (to_norm(s.a), to_norm(s.b));
    let d = [b[0] - a[0], b[1] - a[1]];
    let len = d[0].hypot(d[1]);
    (len.is_finite() && len >= MIN_LENGTH).then(|| Line {
        mid: [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5],
        dir: [d[0] / len, d[1] / len],
        len,
    })
}

/// Length-weighted least-squares vanishing point (unit homogeneous vector) of `lines`; `None`
/// when they are all the same line.
fn vanishing_point(lines: &[Line]) -> Option<[f32; 3]> {
    let mut m = [[0.0_f64; 3]; 3];
    for line in lines {
        let l = line.homogeneous();
        let w = f64::from(line.len);
        for (i, row) in m.iter_mut().enumerate() {
            for (j, cell) in row.iter_mut().enumerate() {
                *cell += w * l[i] * l[j];
            }
        }
    }
    let (values, vector) = smallest_eigenvector(m);
    // Needs a rank-2 system: the middle eigenvalue must be clearly above zero.
    let rank_two = values[1] > 1e-9 * values[2];
    if !rank_two || !vector.iter().all(|c| c.is_finite()) {
        return None;
    }
    // Orient so the vertical points up (`z >= 0`), as the camera looks down.
    let sign = if vector[2] < 0.0 { -1.0 } else { 1.0 };
    Some([
        (sign * vector[0]) as f32,
        (sign * vector[1]) as f32,
        (sign * vector[2]) as f32,
    ])
}

/// Sine of the angle between a segment and the direction from its middle to the vanishing point;
/// finite for a point at infinity too.
fn sin_angle_error(v: &[f32; 3], line: &Line) -> f32 {
    let to_vp = [v[0] - line.mid[0] * v[2], v[1] - line.mid[1] * v[2]];
    let norm = to_vp[0].hypot(to_vp[1]);
    if norm < 1e-9 {
        return 0.0;
    }
    (line.dir[0] * to_vp[1] - line.dir[1] * to_vp[0]).abs() / norm
}

/// Tilt and roll in radians of a unit vanishing point.
fn angles(v: &[f32; 3]) -> (f32, f32) {
    (v[2].atan2(v[0].hypot(v[1])), v[0].atan2(v[1]))
}

/// Delete-one jackknife variance of tilt and roll over `lines`, floored at [`MIN_SIGMA_RAD`].
fn jackknife_variance(lines: &[Line], full: (f32, f32)) -> (f32, f32) {
    let n = lines.len();
    let mut tilt_diffs = Vec::with_capacity(n);
    let mut roll_diffs = Vec::with_capacity(n);
    for skip in 0..n {
        let rest: Vec<Line> = lines
            .iter()
            .enumerate()
            .filter_map(|(i, l)| (i != skip).then_some(*l))
            .collect();
        if let Some(v) = vanishing_point(&rest) {
            let (t, r) = angles(&v);
            tilt_diffs.push(t - full.0);
            roll_diffs.push(wrap_pi(r - full.1));
        }
    }
    let floor = MIN_SIGMA_RAD * MIN_SIGMA_RAD;
    (
        spread(&tilt_diffs, n).max(floor),
        spread(&roll_diffs, n).max(floor),
    )
}

/// Jackknife variance `(n - 1) / n * sum (d - mean)^2`; infinite when no leave-one-out fit worked.
fn spread(diffs: &[f32], n: usize) -> f32 {
    if diffs.is_empty() {
        return f32::INFINITY;
    }
    let mean = diffs.iter().sum::<f32>() / diffs.len() as f32;
    let ss: f32 = diffs.iter().map(|d| (d - mean) * (d - mean)).sum();
    (n as f32 - 1.0) / n as f32 * ss
}

/// Wraps an angle difference to `(-pi, pi]`.
fn wrap_pi(a: f32) -> f32 {
    use core::f32::consts::{PI, TAU};
    let w = (a + PI).rem_euclid(TAU) - PI;
    if w <= -PI { PI } else { w }
}

type Mat3 = [[f64; 3]; 3];

fn mul(a: &Mat3, b: &Mat3) -> Mat3 {
    let mut out = [[0.0; 3]; 3];
    for (i, row) in out.iter_mut().enumerate() {
        for (j, cell) in row.iter_mut().enumerate() {
            *cell = (0..3).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    out
}

fn transpose(a: &Mat3) -> Mat3 {
    let mut out = [[0.0; 3]; 3];
    for (i, row) in out.iter_mut().enumerate() {
        for (j, cell) in row.iter_mut().enumerate() {
            *cell = a[j][i];
        }
    }
    out
}

/// Eigenvalues (ascending) of a symmetric 3x3 matrix and the unit eigenvector of the smallest,
/// by cyclic Jacobi rotations.
fn smallest_eigenvector(m: Mat3) -> ([f64; 3], [f64; 3]) {
    let mut a = m;
    let mut vecs: Mat3 = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    let scale = (m[0][0] + m[1][1] + m[2][2]).abs().max(f64::MIN_POSITIVE);
    for _ in 0..JACOBI_SWEEPS {
        let off = a[0][1].abs() + a[0][2].abs() + a[1][2].abs();
        if off <= 1e-15 * scale {
            break;
        }
        for (p, q) in [(0, 1), (0, 2), (1, 2)] {
            if a[p][q].abs() <= f64::MIN_POSITIVE {
                continue;
            }
            let theta = (a[q][q] - a[p][p]) / (2.0 * a[p][q]);
            let sign = if theta < 0.0 { -1.0 } else { 1.0 };
            let t = sign / (theta.abs() + theta.mul_add(theta, 1.0).sqrt());
            let c = 1.0 / t.mul_add(t, 1.0).sqrt();
            let s = t * c;
            let mut j: Mat3 = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
            j[p][p] = c;
            j[q][q] = c;
            j[p][q] = s;
            j[q][p] = -s;
            a = mul(&transpose(&j), &mul(&a, &j));
            vecs = mul(&vecs, &j);
        }
    }
    let mut order = [0usize, 1, 2];
    order.sort_by(|&i, &j| a[i][i].total_cmp(&a[j][j]));
    let values = order.map(|i| a[i][i]);
    let vector = [vecs[0][order[0]], vecs[1][order[0]], vecs[2][order[0]]];
    (values, vector)
}
