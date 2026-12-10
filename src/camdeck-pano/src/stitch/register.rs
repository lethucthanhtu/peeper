//! Registration of a set of pictures: features for each and accepted matches for the pairs
//! (ADR-0046 section 4, steps 1 to 4). Shared by `stitch` and `locate`.

use image::RgbImage;

use super::budget::{Budget, Progress};
use super::features::{Feature, FeatureConfig, extract};
use super::gray::Gray;
use super::pairs::{PairMatch, register_pair};
use super::{StitchError, parallel};
use crate::manifest::MaskBox;

/// Width of the pictures used for registration; the full-size pictures are only used to render.
pub const REG_WIDTH: usize = 1024;

/// The features of every picture and the scale between registration and full-size pixels.
pub struct Registered {
    pub features: Vec<Vec<Feature>>,
    /// Registration pixels per full-size pixel.
    pub scale: f64,
    /// Focal length in registration pixels implied by the field of view prior.
    pub prior_focal: f64,
}

/// Extracts features from `images` (all the same size). `masks[k]` are the rectangles to skip in
/// picture `k`. Runs four pictures at a time and reports progress after each group.
pub fn extract_features(
    images: &[RgbImage],
    masks: &[&[MaskBox]],
    hfov_prior_deg: f64,
    budget: &Budget,
    progress: Progress,
) -> Result<Registered, StitchError> {
    let first = images
        .first()
        .ok_or(StitchError::TooFewFrames { found: 0 })?;
    let reg_width = REG_WIDTH.min(first.width() as usize);
    let scale = reg_width as f64 / f64::from(first.width());
    let hfov = hfov_prior_deg.clamp(10.0, 170.0);
    let prior_focal = reg_width as f64 / 2.0 / (hfov.to_radians() / 2.0).tan();
    let cfg = FeatureConfig::default();
    let indices: Vec<usize> = (0..images.len()).collect();
    let mut features = Vec::with_capacity(images.len());
    for group in indices.chunks(parallel::MAX_THREADS) {
        budget.check()?;
        let done = parallel::map(group, |_, &k| {
            let gray = Gray::from_rgb(&images[k]).downscaled_to_width(reg_width);
            extract(
                &gray,
                prior_focal as f32,
                masks.get(k).copied().unwrap_or(&[]),
                &cfg,
            )
        });
        features.extend(done);
        progress("features", features.len() as u32, images.len() as u32);
    }
    Ok(Registered {
        features,
        scale,
        prior_focal,
    })
}

/// Accepted matches between every pair of pictures (`i < j`), at most `limit` in flight per
/// progress report.
pub fn match_all_pairs(
    features: &[Vec<Feature>],
    budget: &Budget,
    progress: Progress,
) -> Result<Vec<PairMatch>, StitchError> {
    let mut jobs = Vec::new();
    for i in 0..features.len() {
        for j in i + 1..features.len() {
            jobs.push((i, j));
        }
    }
    let total = jobs.len() as u32;
    let mut accepted = Vec::new();
    let mut done = 0u32;
    for group in jobs.chunks(16) {
        budget.check()?;
        let found = parallel::map(group, |_, &(i, j)| {
            register_pair(i, &features[i], j, &features[j], (i * 1000 + j) as u64)
        });
        accepted.extend(found.into_iter().flatten());
        done += group.len() as u32;
        progress("matching", done, total);
    }
    Ok(accepted)
}
