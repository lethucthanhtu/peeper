//! Robust fusion of the candidate placements one camera gets from its placed neighbours.
//!
//! Each link from a placed camera gives one candidate world pose. The seed is the candidate most
//! others agree with (RANSAC-style: count first, information only breaks ties), so one tight but
//! wrong pairing cannot outvote several looser ones. The candidates that agree with the seed
//! (within their combined uncertainty) are averaged, weighted by their information; the rest are
//! dropped as outliers.

use super::link::{Cov2, Link, trace, wrap};
use crate::estimate::Method;

/// 99 % quantile of chi-square with two degrees of freedom: positions further apart than this
/// (in combined sigmas, squared) disagree.
const AGREE_CHI2: f64 = 9.21;
/// Floor on the position spread used to decide agreement, metres: two near-exact links still
/// agree within detector noise.
const AGREE_FLOOR_M: f64 = 1.0;
/// Headings further apart than this many combined sigmas disagree.
const AGREE_YAW_SIGMAS: f64 = 3.0;
/// Floor on the heading spread used to decide agreement, radians.
const AGREE_FLOOR_YAW: f64 = 0.1;
/// Added to every covariance before inverting it, so a near-exact link stays invertible.
const COV_FLOOR: f64 = 1e-6;

/// The fused world pose of one camera from its candidates; `None` without candidates.
pub(super) fn fuse(cands: &[Link]) -> Option<Link> {
    let seed = cands
        .iter()
        .map(|c| (c, support(c, cands)))
        .max_by(|(a, sa), (b, sb)| {
            sa.0.cmp(&sb.0)
                .then_with(|| sa.1.total_cmp(&sb.1))
                .then_with(|| trace(b.cov).total_cmp(&trace(a.cov)))
        })?
        .0;
    let inliers: Vec<&Link> = cands.iter().filter(|c| agree(seed, c)).collect();
    Some(mean(&inliers))
}

/// How many candidates agree with `c` (including `c` itself), and their summed information.
fn support(c: &Link, cands: &[Link]) -> (usize, f64) {
    cands
        .iter()
        .filter(|o| agree(c, o))
        .fold((0, 0.0), |(n, info), o| {
            (n + 1, info + 1.0 / (trace(o.cov) + COV_FLOOR))
        })
}

/// Whether two candidates place the camera at the same spot with the same heading.
fn agree(a: &Link, b: &Link) -> bool {
    let d = [a.t[0] - b.t[0], a.t[1] - b.t[1]];
    let floor = AGREE_FLOOR_M * AGREE_FLOOR_M;
    let spread = [
        [a.cov[0][0] + b.cov[0][0] + floor, a.cov[0][1] + b.cov[0][1]],
        [a.cov[1][0] + b.cov[1][0], a.cov[1][1] + b.cov[1][1] + floor],
    ];
    let Some(inv) = invert(spread) else {
        return false;
    };
    let m2 =
        d[0] * (inv[0][0] * d[0] + inv[0][1] * d[1]) + d[1] * (inv[1][0] * d[0] + inv[1][1] * d[1]);
    let yaw_sigma = (a.yaw_var + b.yaw_var).sqrt().max(AGREE_FLOOR_YAW);
    m2 <= AGREE_CHI2 && wrap(a.yaw - b.yaw).abs() <= AGREE_YAW_SIGMAS * yaw_sigma
}

/// Information-weighted mean of candidates that agree; the result is at least as certain as the
/// most certain of them.
fn mean(cands: &[&Link]) -> Link {
    let mut info = [[0.0; 2]; 2];
    let mut info_t = [0.0; 2];
    let (mut ys, mut yc, mut yaw_info) = (0.0, 0.0, 0.0);
    let (mut scale_sum, mut scale_w) = (0.0, 0.0);
    let mut method = Method::Transit;
    let mut yaw_seen = false;
    let mut pivot = [0.0; 2];
    for c in cands {
        let w = invert(floored(c.cov)).unwrap_or([[0.0; 2]; 2]);
        for i in 0..2 {
            for j in 0..2 {
                info[i][j] += w[i][j];
            }
            info_t[i] += w[i][0] * c.t[0] + w[i][1] * c.t[1];
        }
        let wy = 1.0 / (c.yaw_var + COV_FLOOR);
        ys += wy * c.yaw.sin();
        yc += wy * c.yaw.cos();
        yaw_info += wy;
        let ws = 1.0 / (trace(c.cov) + COV_FLOOR);
        scale_sum += ws * c.scale;
        scale_w += ws;
        pivot = [pivot[0] + ws * c.pivot[0], pivot[1] + ws * c.pivot[1]];
        if !matches!(c.method, Method::Transit) {
            method = c.method;
        }
        yaw_seen |= c.yaw_seen;
    }
    let cov = invert(info).unwrap_or([[0.0; 2]; 2]);
    Link {
        t: [
            cov[0][0] * info_t[0] + cov[0][1] * info_t[1],
            cov[1][0] * info_t[0] + cov[1][1] * info_t[1],
        ],
        yaw: ys.atan2(yc),
        scale: scale_sum / scale_w,
        cov,
        yaw_var: 1.0 / yaw_info,
        method,
        yaw_seen,
        pivot: [pivot[0] / scale_w, pivot[1] / scale_w],
    }
}

fn floored(c: Cov2) -> Cov2 {
    [
        [c[0][0] + COV_FLOOR, c[0][1]],
        [c[1][0], c[1][1] + COV_FLOOR],
    ]
}

/// Inverse of a 2x2 matrix; `None` when it is singular.
fn invert(m: Cov2) -> Option<Cov2> {
    let det = m[0][0] * m[1][1] - m[0][1] * m[1][0];
    (det.abs() > f64::EPSILON && det.is_finite()).then(|| {
        [
            [m[1][1] / det, -m[0][1] / det],
            [-m[1][0] / det, m[0][0] / det],
        ]
    })
}

#[cfg(test)]
mod tests;
