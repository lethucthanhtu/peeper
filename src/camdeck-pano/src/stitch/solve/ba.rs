//! Bundle adjustment: Levenberg-Marquardt over one rotation per frame (frame 0 is fixed) and one
//! shared focal length, minimising the angle between the two rays of every inlier match with a
//! Huber loss (ADR-0046 section 4, step 7).
//!
//! Each match only involves two frames and the focal length, so the normal equations are
//! assembled pair by pair from numerical derivatives of a small residual vector.

use crate::geom::mat3::{self, Mat3, Vec3};

use super::PairMatch;
use crate::stitch::pairs::INLIER_PX;

const MAX_ITERATIONS: usize = 50;
/// Matches per pair used in the fit; more only costs time.
const MAX_POINTS: usize = 80;
/// Huber transition, in registration pixels.
const HUBER_PX: f64 = 2.0;
const ROTATION_STEP: f64 = 1e-6;
const FOCAL_STEP: f64 = 1e-3;
/// The shared focal length may move this far (low, high) from its starting estimate; beyond that\n/// the fit is trading focal length for error, not finding it.
const FOCAL_RANGE: (f64, f64) = (0.75, 1.33);

/// The adjusted scene.
pub struct Refined {
    pub rotations: Vec<Mat3>,
    pub focal: f64,
    /// Root mean square error of the inlier matches that touch each frame.
    pub frame_rms: Vec<f64>,
    /// Root mean square error over all matches.
    pub rms_px: f64,
    /// Share of matches still off by more than twice the inlier threshold.
    pub outlier_share: f64,
}

struct Block {
    i: usize,
    j: usize,
    points: Vec<([f64; 2], [f64; 2])>,
}

/// One parameter of a pair's residual: a rotation axis of frame `i` or `j`, or the focal length.
#[derive(Clone, Copy)]
enum Param {
    Rotation { frame: usize, axis: usize },
    Focal,
}

pub fn refine(mut rotations: Vec<Mat3>, mut focal: f64, pairs: &[PairMatch]) -> Refined {
    let blocks: Vec<Block> = pairs
        .iter()
        .map(|p| Block {
            i: p.i,
            j: p.j,
            points: thin(&p.points),
        })
        .collect();
    let n_params = 3 * (rotations.len() - 1) + 1;
    let focal_range = (focal * FOCAL_RANGE.0, focal * FOCAL_RANGE.1);
    let mut lambda = 1e-3;
    for _ in 0..MAX_ITERATIONS {
        let (mut jtj, jtr, cost) = normal_equations(&blocks, &rotations, focal, n_params);
        let mut improved = false;
        for _ in 0..8 {
            let mut damped = jtj.clone();
            for (k, row) in damped.iter_mut().enumerate() {
                row[k] += lambda * (jtj[k][k] + 1e-9);
            }
            let Some(step) = mat3::solve_linear(damped, jtr.iter().map(|v| -v).collect()) else {
                lambda *= 4.0;
                continue;
            };
            let (new_rotations, new_focal) = apply(&rotations, focal, &step, focal_range);
            if total_cost(&blocks, &new_rotations, new_focal) < cost {
                rotations = new_rotations;
                focal = new_focal;
                lambda = (lambda / 3.0).max(1e-9);
                improved = step.iter().map(|s| s * s).sum::<f64>().sqrt() > 1e-9;
                break;
            }
            lambda *= 4.0;
        }
        jtj.clear();
        if !improved {
            break;
        }
    }
    let (frame_rms, rms_px, outlier_share) = errors(&blocks, &rotations, focal);
    Refined {
        rotations,
        focal,
        frame_rms,
        rms_px,
        outlier_share,
    }
}

/// At most [`MAX_POINTS`] evenly spaced points.
fn thin(points: &[([f64; 2], [f64; 2])]) -> Vec<([f64; 2], [f64; 2])> {
    if points.len() <= MAX_POINTS {
        return points.to_vec();
    }
    (0..MAX_POINTS)
        .map(|k| points[k * points.len() / MAX_POINTS])
        .collect()
}

fn ray(r: &Mat3, p: [f64; 2], focal: f64) -> Vec3 {
    mat3::normalize(mat3::mul_vec(r, [p[0], p[1], focal])).unwrap_or([0.0, 0.0, 1.0])
}

/// Residuals of one pair in pixels: three per match, the difference of the two unit rays times
/// the focal length.
fn residuals(ri: &Mat3, rj: &Mat3, focal: f64, points: &[([f64; 2], [f64; 2])]) -> Vec<f64> {
    let mut out = Vec::with_capacity(points.len() * 3);
    for (a, b) in points {
        let (ra, rb) = (ray(ri, *a, focal), ray(rj, *b, focal));
        out.extend((0..3).map(|k| (ra[k] - rb[k]) * focal));
    }
    out
}

fn robust(norm: f64) -> f64 {
    if norm <= HUBER_PX {
        norm * norm
    } else {
        2.0 * HUBER_PX * norm - HUBER_PX * HUBER_PX
    }
}

fn total_cost(blocks: &[Block], rotations: &[Mat3], focal: f64) -> f64 {
    blocks
        .iter()
        .map(|b| {
            let r = residuals(&rotations[b.i], &rotations[b.j], focal, &b.points);
            r.chunks(3)
                .map(|c| robust(mat3::norm([c[0], c[1], c[2]])))
                .sum::<f64>()
        })
        .sum()
}

/// Slot of a frame's first rotation parameter; frame 0 is the fixed reference.
fn slot(frame: usize) -> Option<usize> {
    frame.checked_sub(1).map(|f| 3 * f)
}

fn perturbed(r: &Mat3, axis: usize) -> Mat3 {
    let mut w = [0.0; 3];
    w[axis] = ROTATION_STEP;
    mat3::mul(&mat3::rodrigues(w), r)
}

/// `J^T W J`, `J^T W r` and the robust cost at the current estimate.
fn normal_equations(
    blocks: &[Block],
    rotations: &[Mat3],
    focal: f64,
    n: usize,
) -> (Vec<Vec<f64>>, Vec<f64>, f64) {
    let mut jtj = vec![vec![0.0; n]; n];
    let mut jtr = vec![0.0; n];
    let mut cost = 0.0;
    let focal_slot = n - 1;
    for b in blocks {
        let (ri, rj) = (&rotations[b.i], &rotations[b.j]);
        let base = residuals(ri, rj, focal, &b.points);
        let mut params: Vec<(usize, Param)> = Vec::new();
        for (frame, _) in [(b.i, ri), (b.j, rj)] {
            if let Some(s) = slot(frame) {
                params.extend((0..3).map(|axis| (s + axis, Param::Rotation { frame, axis })));
            }
        }
        params.push((focal_slot, Param::Focal));
        let columns: Vec<Vec<f64>> = params
            .iter()
            .map(|(_, p)| {
                let moved = match *p {
                    Param::Rotation { frame, axis } if frame == b.i => {
                        residuals(&perturbed(ri, axis), rj, focal, &b.points)
                    }
                    Param::Rotation { axis, .. } => {
                        residuals(ri, &perturbed(rj, axis), focal, &b.points)
                    }
                    Param::Focal => residuals(ri, rj, focal + FOCAL_STEP, &b.points),
                };
                let h = if matches!(p, Param::Focal) {
                    FOCAL_STEP
                } else {
                    ROTATION_STEP
                };
                moved.iter().zip(&base).map(|(m, r)| (m - r) / h).collect()
            })
            .collect();
        for q in 0..b.points.len() {
            let r = &base[3 * q..3 * q + 3];
            let norm = mat3::norm([r[0], r[1], r[2]]);
            cost += robust(norm);
            let w = if norm <= HUBER_PX {
                1.0
            } else {
                HUBER_PX / norm
            };
            for (a, (sa, _)) in params.iter().enumerate() {
                let ja = &columns[a][3 * q..3 * q + 3];
                jtr[*sa] += w * (0..3).map(|k| ja[k] * r[k]).sum::<f64>();
                for (c, (sc, _)) in params.iter().enumerate() {
                    let jc = &columns[c][3 * q..3 * q + 3];
                    jtj[*sa][*sc] += w * (0..3).map(|k| ja[k] * jc[k]).sum::<f64>();
                }
            }
        }
    }
    (jtj, jtr, cost)
}

fn apply(rotations: &[Mat3], focal: f64, step: &[f64], range: (f64, f64)) -> (Vec<Mat3>, f64) {
    let updated = rotations
        .iter()
        .enumerate()
        .map(|(f, r)| match slot(f) {
            Some(s) => mat3::mul(&mat3::rodrigues([step[s], step[s + 1], step[s + 2]]), r),
            None => *r,
        })
        .collect();
    (
        updated,
        (focal + step[step.len() - 1]).clamp(range.0, range.1),
    )
}

/// Root mean square error per frame and overall, counting each match's three residuals as one
/// pixel error.
fn errors(blocks: &[Block], rotations: &[Mat3], focal: f64) -> (Vec<f64>, f64, f64) {
    let mut per_frame = vec![(0.0, 0usize); rotations.len()];
    let (mut total, mut count, mut outliers) = (0.0, 0usize, 0usize);
    for b in blocks {
        let r = residuals(&rotations[b.i], &rotations[b.j], focal, &b.points);
        for c in r.chunks(3) {
            let sq = c.iter().map(|v| v * v).sum::<f64>();
            outliers += usize::from(sq > (2.0 * f64::from(INLIER_PX)).powi(2));
            // Counted only up to the inlier threshold twice over, so one wild match cannot hide
            // an otherwise good frame but also cannot dominate it.
            let sq = sq.min((2.0 * f64::from(INLIER_PX)).powi(2));
            for f in [b.i, b.j] {
                per_frame[f].0 += sq;
                per_frame[f].1 += 1;
            }
            total += sq;
            count += 1;
        }
    }
    let rms = |sum: f64, n: usize| if n == 0 { 0.0 } else { (sum / n as f64).sqrt() };
    (
        per_frame.iter().map(|&(s, n)| rms(s, n)).collect(),
        rms(total, count),
        if count == 0 {
            0.0
        } else {
            outliers as f64 / count as f64
        },
    )
}
