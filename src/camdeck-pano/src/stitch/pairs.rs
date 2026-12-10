//! Pairwise registration: matches, a RANSAC homography from `camdeck-geo`, and the focal length
//! each homography implies (ADR-0046 section 4, steps 4 and 5).

use camdeck_geo::homography::Homography;
use camdeck_geo::ransac::ransac;

use super::features::Feature;
use super::matching::match_features;

/// Reprojection threshold in registration pixels.
pub const INLIER_PX: f32 = 3.0;
/// A pair is accepted with at least this many inliers...
pub const MIN_INLIERS: usize = 25;
/// ...and at least this share of the matches being inliers.
pub const MIN_INLIER_RATIO: f64 = 0.3;
const RANSAC_ITERS: u32 = 1000;

/// An accepted pair of frames.
#[derive(Clone, Debug)]
pub struct PairMatch {
    pub i: usize,
    pub j: usize,
    /// Maps centred pixels of frame `i` onto frame `j`.
    pub homography: Homography,
    /// Inlier point pairs `(in frame i, in frame j)`.
    pub points: Vec<([f64; 2], [f64; 2])>,
}

/// Registers frame `j` against frame `i`; `None` when they do not share enough.
pub fn register_pair(
    i: usize,
    a: &[Feature],
    j: usize,
    b: &[Feature],
    seed: u64,
) -> Option<PairMatch> {
    let matches = match_features(a, b);
    if matches.len() < MIN_INLIERS {
        return None;
    }
    let samples: Vec<([f64; 2], [f64; 2])> =
        matches.iter().map(|&(p, q)| (a[p].pos, b[q].pos)).collect();
    let (homography, inliers) = ransac(
        &samples,
        4,
        Homography::from_points,
        |h, s| match h.apply(s.0) {
            Some(p) => ((p[0] - s.1[0]).hypot(p[1] - s.1[1])) as f32,
            None => f32::INFINITY,
        },
        INLIER_PX,
        RANSAC_ITERS,
        seed,
    )?;
    let ratio = inliers.len() as f64 / matches.len() as f64;
    if inliers.len() < MIN_INLIERS || ratio < MIN_INLIER_RATIO {
        return None;
    }
    let points = inliers.iter().map(|&k| samples[k]).collect();
    Some(PairMatch {
        i,
        j,
        homography,
        points,
    })
}

/// The focal length (in pixels) at which `h` is a pure rotation between two views of the same
/// camera (Szeliski and Shum; derivation in ADR-0046). Uses the row and column orthogonality and
/// equal-norm conditions and averages the ones that are well conditioned. `None` for a pair
/// that barely turned: its homography says nothing about the focal length.
pub fn focal_from_homography(h: &Homography) -> Option<f64> {
    let m = &h.0;
    let (h0, h1, h2, h3, h4, h5, h6, h7) = (
        m[0][0], m[0][1], m[0][2], m[1][0], m[1][1], m[1][2], m[2][0], m[2][1],
    );
    let mut estimates = Vec::new();
    let mut take = |num: f64, den: f64, scale: f64| {
        if den.abs() > 1e-9 * scale.max(1.0) && (num / den).is_finite() && num / den > 0.0 {
            estimates.push((num / den).sqrt());
        }
    };
    // Camera 0: rows of R orthogonal; rows of equal length.
    take(-h2 * h5, h0 * h3 + h1 * h4, 1.0);
    take(
        h5 * h5 - h2 * h2,
        h0 * h0 + h1 * h1 - h3 * h3 - h4 * h4,
        1.0,
    );
    // Camera 1: columns orthogonal; columns of equal length.
    take(-(h0 * h1 + h3 * h4), h6 * h7, 1e-3);
    take(
        h1 * h1 + h4 * h4 - h0 * h0 - h3 * h3,
        h6 * h6 - h7 * h7,
        1e-3,
    );
    if estimates.is_empty() {
        return None;
    }
    Some(estimates.iter().sum::<f64>() / estimates.len() as f64)
}

#[cfg(test)]
mod tests;
