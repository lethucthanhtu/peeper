//! From pairwise matches to one pose per frame (ADR-0046 section 4, steps 5 to 8).
//!
//! Open-loop cameras give no angles, so poses come from the images alone: a maximum spanning
//! tree of the best-matching pairs chains rotations, bundle adjustment refines all of them and
//! one shared focal length, and wave correction levels the horizon. The first frame is the
//! reference: it ends at yaw 0.

mod ba;
mod init;
mod level;

pub use init::relative_rotation;

use crate::geom::mat3::Mat3;

use super::StitchError;
use super::pairs::{INLIER_PX, PairMatch, focal_from_homography};

/// The solved scene.
#[derive(Clone, Debug)]
pub struct Solution {
    /// Camera-to-world rotation of every frame.
    pub rotations: Vec<Mat3>,
    /// Shared focal length in registration pixels.
    pub focal: f64,
    /// Per frame, `0..=1`: inlier support times fit quality (see [`confidence`]).
    pub confidence: Vec<f64>,
}

/// Largest fit error, in multiples of the inlier threshold, that still counts as consistent.
const MAX_RMS_FACTOR: f64 = 1.5;
/// Largest share of matches that may stay badly off (a pair that contradicts the rest).
const MAX_OUTLIER_SHARE: f64 = 0.05;

/// Groups of frame positions joined by accepted pairs, each sorted, ordered by first member.
pub fn components(frames: usize, pairs: &[PairMatch]) -> Vec<Vec<usize>> {
    let mut label: Vec<usize> = (0..frames).collect();
    for p in pairs {
        let (from, to) = (label[p.j], label[p.i]);
        if from != to {
            label
                .iter_mut()
                .filter(|l| **l == from)
                .for_each(|l| *l = to);
        }
    }
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for f in 0..frames {
        match groups.iter_mut().find(|g| label[g[0]] == label[f]) {
            Some(g) => g.push(f),
            None => groups.push(vec![f]),
        }
    }
    groups
}

/// Solves a connected set of frames. `prior_focal` is the registration-pixel focal length
/// implied by the manifest's field of view prior, used when the pairs do not determine one.
pub fn solve(
    frames: usize,
    pairs: &[PairMatch],
    prior_focal: f64,
) -> Result<Solution, StitchError> {
    let focal = estimate_focal(pairs, prior_focal);
    let start = init::initial_rotations(frames, pairs, focal).ok_or(StitchError::Inconsistent {
        rms_px: f64::INFINITY,
    })?;
    let refined = ba::refine(start, focal, pairs);
    let mut rotations = refined.rotations;
    level::level(&mut rotations);
    if !refined.rms_px.is_finite()
        || !refined.outlier_share.is_finite()
        || refined.rms_px > MAX_RMS_FACTOR * f64::from(INLIER_PX)
        || refined.outlier_share > MAX_OUTLIER_SHARE
    {
        return Err(StitchError::Inconsistent {
            rms_px: refined.rms_px,
        });
    }
    let confidence = confidence(frames, pairs, &refined.frame_rms);
    Ok(Solution {
        rotations,
        focal: refined.focal,
        confidence,
    })
}

/// Median of the per-pair focal lengths, or the prior when none is usable or the median is
/// implausible (outside half to double the prior).
fn estimate_focal(pairs: &[PairMatch], prior: f64) -> f64 {
    let mut estimates: Vec<f64> = pairs
        .iter()
        .filter_map(|p| focal_from_homography(&p.homography))
        .collect();
    estimates.sort_by(f64::total_cmp);
    match estimates.get(estimates.len() / 2) {
        Some(&f) if f > prior * 0.5 && f < prior * 2.0 => f,
        _ => prior,
    }
}

/// Per frame: how many inliers support it (full marks at 100) times how well it fits
/// (`1` at zero error, `0` at the inlier threshold). A frame with one weak pair scores low even
/// when the chain holds.
fn confidence(frames: usize, pairs: &[PairMatch], frame_rms: &[f64]) -> Vec<f64> {
    let mut support = vec![0usize; frames];
    for p in pairs {
        support[p.i] += p.points.len();
        support[p.j] += p.points.len();
    }
    (0..frames)
        .map(|f| {
            let strength = (support[f] as f64 / 100.0).min(1.0);
            let fit = (1.0 - frame_rms[f] / f64::from(INLIER_PX)).clamp(0.0, 1.0);
            strength * fit
        })
        .collect()
}

#[cfg(test)]
mod tests;
