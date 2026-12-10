//! Turns pairwise evidence into a [`Link`] from camera `b`'s frame into camera `a`'s.

use super::PairEvidence;
use super::link::{Cov2, Link, add_cov, lever_cov, rotate, wrap};
use crate::estimate::Method;
use crate::ransac::ransac;
use crate::solve::Similarity2;

/// Typical walking speed in metres per second.
const WALK_SPEED_MPS: f64 = 1.3;
/// Relative spread of walking speeds between people.
const WALK_SPEED_CV: f64 = 0.2 / WALK_SPEED_MPS;
/// Relative error of the population's mean speed (people hurry or dawdle on a given site).
const SYSTEMATIC_CV: f64 = 0.1;
/// Heading error of a walker at a zone, in radians.
const HEADING_SIGMA: f64 = 0.05;
/// Position error of a zone centre in metres.
const ZONE_SIGMA_M: f64 = 0.5;

/// Largest distance, in metres, at which a shared point still agrees with the fitted pose.
const INLIER_M: f32 = 1.0;
/// RANSAC rounds for shared points.
const ROUNDS: u32 = 100;
/// Fixed seed so the solve is deterministic.
const SEED: u64 = 0x5EED_CA11;
/// Inliers needed before shared points count as evidence.
const MIN_INLIERS: usize = 3;
/// Floor on the residual sigma of shared points in metres (detector foot noise).
const MIN_SIGMA_M: f64 = 0.1;
/// Accepted range of the fitted scale between two ground frames.
const SCALE_RANGE: (f64, f64) = (0.5, 2.0);

/// Link from shared ground points; `None` without a consistent set of at least three.
pub(super) fn shared_link(pairs: &[([f32; 2], [f32; 2])]) -> Option<Link> {
    // The evidence lists (point in a, point in b); the fit maps b onto a.
    let flipped: Vec<([f32; 2], [f32; 2])> = pairs.iter().map(|&(a, b)| (b, a)).collect();
    let (fit, inliers) = ransac(
        &flipped,
        2,
        Similarity2::fit,
        |m, &(from, to)| {
            let p = m.apply(from);
            (p[0] - to[0]).hypot(p[1] - to[1])
        },
        INLIER_M,
        ROUNDS,
        SEED,
    )?;
    if inliers.len() < MIN_INLIERS {
        return None;
    }
    let scale = f64::from(fit.scale);
    if !(SCALE_RANGE.0..=SCALE_RANGE.1).contains(&scale) {
        return None;
    }
    let n = inliers.len() as f64;
    let (mut rss, mut cx, mut cy) = (0.0_f64, 0.0_f64, 0.0_f64);
    for &i in &inliers {
        let (from, to) = flipped[i];
        let p = fit.apply(from);
        rss += f64::from(p[0] - to[0]).powi(2) + f64::from(p[1] - to[1]).powi(2);
        cx += f64::from(from[0]);
        cy += f64::from(from[1]);
    }
    let centroid = [cx / n, cy / n];
    let spread: f64 = inliers
        .iter()
        .map(|&i| {
            let from = flipped[i].0;
            (f64::from(from[0]) - centroid[0]).powi(2) + (f64::from(from[1]) - centroid[1]).powi(2)
        })
        .sum();
    let dof = (2.0 * n - 4.0).max(1.0);
    let var = (rss / dof).max(MIN_SIGMA_M * MIN_SIGMA_M);
    let yaw_var = var / (scale * scale * spread.max(1e-9));
    let lever = rotate(centroid, f64::from(fit.yaw));
    let lever = [scale * lever[0], scale * lever[1]];
    let round: Cov2 = [[var / n, 0.0], [0.0, var / n]];
    Some(Link {
        t: [f64::from(fit.tx), f64::from(fit.ty)],
        yaw: f64::from(fit.yaw),
        scale,
        cov: add_cov(round, lever_cov(lever, yaw_var)),
        yaw_var,
        method: Method::SharedFeatures,
        yaw_seen: true,
        pivot: [0.0, 0.0],
    })
}

/// Link from walk-throughs: the gap length is the median walking time at the typical speed,
/// laid along the exit heading. Position error is long along the walk (speed) and short across.
pub(super) fn transit_link(
    exit_a: [f32; 2],
    dir_a: f32,
    entry_b: [f32; 2],
    dir_b: f32,
    seconds: &[f32],
) -> Option<Link> {
    let mut times: Vec<f64> = seconds
        .iter()
        .map(|&s| f64::from(s))
        .filter(|s| s.is_finite() && *s > 0.0)
        .collect();
    let finite_inputs = exit_a
        .iter()
        .chain(&entry_b)
        .chain(&[dir_a, dir_b])
        .all(|v| v.is_finite());
    if times.is_empty() || !finite_inputs {
        return None;
    }
    times.sort_by(f64::total_cmp);
    let n = times.len() as f64;
    let median = if times.len() % 2 == 1 {
        times[times.len() / 2]
    } else {
        (times[times.len() / 2 - 1] + times[times.len() / 2]) / 2.0
    };
    let mean = times.iter().sum::<f64>() / n;
    let time_cv = if times.len() > 1 {
        (times.iter().map(|t| (t - mean).powi(2)).sum::<f64>() / (n - 1.0)).sqrt() / median
    } else {
        0.0
    };
    let gap = WALK_SPEED_MPS * median;
    let (dir_a, dir_b) = (f64::from(dir_a), f64::from(dir_b));
    let u = [dir_a.sin(), dir_a.cos()];
    let entry_in_a = [
        f64::from(exit_a[0]) + gap * u[0],
        f64::from(exit_a[1]) + gap * u[1],
    ];
    let yaw = wrap(dir_a - dir_b);
    let spun = rotate([f64::from(entry_b[0]), f64::from(entry_b[1])], yaw);
    let cv = WALK_SPEED_CV.max(time_cv);
    let along = gap * gap * (SYSTEMATIC_CV * SYSTEMATIC_CV + cv * cv / n) + ZONE_SIGMA_M.powi(2);
    let across = (gap * HEADING_SIGMA).powi(2) + ZONE_SIGMA_M.powi(2);
    let v = [u[1], -u[0]];
    let walk: Cov2 = [
        [
            along * u[0] * u[0] + across * v[0] * v[0],
            along * u[0] * u[1] + across * v[0] * v[1],
        ],
        [
            along * u[1] * u[0] + across * v[1] * v[0],
            along * u[1] * u[1] + across * v[1] * v[1],
        ],
    ];
    let yaw_var = 2.0 * HEADING_SIGMA * HEADING_SIGMA;
    Some(Link {
        t: [entry_in_a[0] - spun[0], entry_in_a[1] - spun[1]],
        yaw,
        scale: 1.0,
        cov: add_cov(walk, lever_cov(spun, yaw_var)),
        yaw_var,
        method: Method::Transit,
        yaw_seen: false,
        // Halfway back along the unseen walk: the likeliest place of a bend the cameras missed.
        pivot: [
            f64::from(entry_b[0]) - gap / 2.0 * dir_b.sin(),
            f64::from(entry_b[1]) - gap / 2.0 * dir_b.cos(),
        ],
    })
}

/// Link for one piece of pairwise evidence.
pub(super) fn link_of(ev: &PairEvidence) -> Option<Link> {
    match ev {
        PairEvidence::SharedPoints(pairs) => shared_link(pairs),
        PairEvidence::Transit {
            exit_a,
            dir_a,
            entry_b,
            dir_b,
            seconds,
        } => transit_link(*exit_a, *dir_a, *entry_b, *dir_b, seconds),
        PairEvidence::Offset {
            shift,
            yaw,
            shift_var,
            yaw_var,
            pivot,
        } => offset_link(*shift, *yaw, [*shift_var, *yaw_var], *pivot),
    }
}

/// Link from a directly measured pose; `None` when a value is not finite or a variance is not
/// above zero (an exact offset would outvote everything else).
fn offset_link(shift: [f32; 2], yaw: f32, vars: [f32; 2], pivot: [f32; 2]) -> Option<Link> {
    let finite = shift
        .iter()
        .chain(&pivot)
        .chain(&[yaw])
        .all(|v| v.is_finite());
    let spread = vars.iter().all(|v| v.is_finite() && *v > 0.0);
    let [shift_var, yaw_var] = vars;
    if !(finite && spread) {
        return None;
    }
    let v = f64::from(shift_var);
    Some(Link {
        t: [f64::from(shift[0]), f64::from(shift[1])],
        yaw: wrap(f64::from(yaw)),
        scale: 1.0,
        cov: [[v, 0.0], [0.0, v]],
        yaw_var: f64::from(yaw_var),
        method: Method::Transit,
        yaw_seen: false,
        pivot: [f64::from(pivot[0]), f64::from(pivot[1])],
    })
}
