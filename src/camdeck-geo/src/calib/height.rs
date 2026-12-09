//! Camera height from foot and head pixels of standing people.
//!
//! With the tilt and roll known, a foot pixel and the head pixel above it fix the ratio `k` of
//! the person's height `p` to the camera height `H`. Back-project both pixels onto the ground
//! with a unit-height camera (`g_foot`, `g_head`, distances from the point under the camera): the
//! head ray reaches the ground `H / (H - p)` times further than the foot, so
//! `k = p / H = 1 - |g_foot| / |g_head|`. Averaging `k` over people and dividing the prior person
//! height by it gives `H`.

use crate::camera::PinholeCamera;
use crate::estimate::{Estimate, Method, Source};

/// Prior person height: mean in metres and its standard deviation.
const PRIOR_HEIGHT_M: f32 = 1.7;
const PRIOR_SIGMA_M: f32 = 0.1;
/// Extra relative uncertainty `SMALL_SAMPLE_REL / n`: a few people can all be children, bending
/// or wrongly boxed, so one person is only a rough guess (35 %) and it fades as people agree.
const SMALL_SAMPLE_REL: f32 = 0.35;
/// Height-to-camera-height ratios outside this range are impossible for a person on the ground.
const MIN_RATIO: f32 = 0.02;
const MAX_RATIO: f32 = 0.98;
/// With three or more people, ratios further than this fraction from the median are dropped.
const OUTLIER_REL: f32 = 0.4;

/// Camera height in metres (see the module docs); `None` when no person gives a usable ratio.
pub(super) fn height_from_people(
    cam: &PinholeCamera,
    people: &[([f32; 2], [f32; 2])],
) -> Option<Estimate<f32>> {
    cam.validate().ok()?;
    let unit = PinholeCamera {
        height_m: 1.0,
        ..*cam
    };
    let ratios: Vec<f32> = people
        .iter()
        .filter_map(|&(foot, head)| height_ratio(&unit, foot, head))
        .collect();
    let ratios = reject_outliers(ratios);
    let n = ratios.len() as f32;
    let mean = ratios.iter().sum::<f32>() / n;
    if ratios.is_empty() || !mean.is_finite() || mean <= 0.0 {
        return None;
    }
    let prior_rel = PRIOR_SIGMA_M / PRIOR_HEIGHT_M;
    let sample_rel = if ratios.len() > 1 {
        let var = ratios.iter().map(|k| (k - mean) * (k - mean)).sum::<f32>() / (n - 1.0);
        var.sqrt() / mean
    } else {
        0.0
    };
    let rel = (prior_rel.max(sample_rel) / n.sqrt()).hypot(SMALL_SAMPLE_REL / n);
    let height = PRIOR_HEIGHT_M / mean;
    let cov = (height * rel) * (height * rel);
    (height.is_finite() && cov.is_finite()).then_some(Estimate {
        value: height,
        cov,
        source: Source::Auto(Method::PersonHeight),
    })
}

/// `p / H` of one person, using a camera of height 1; `None` when a pixel is at or above the
/// horizon, not finite, or the head is not clearly above the foot.
fn height_ratio(unit: &PinholeCamera, foot: [f32; 2], head: [f32; 2]) -> Option<f32> {
    let g_foot = unit.image_to_ground(foot)?;
    let g_head = unit.image_to_ground(head)?;
    let (r_foot, r_head) = (g_foot[0].hypot(g_foot[1]), g_head[0].hypot(g_head[1]));
    if r_head <= f32::EPSILON {
        return None;
    }
    let k = 1.0 - r_foot / r_head;
    (MIN_RATIO..=MAX_RATIO).contains(&k).then_some(k)
}

/// Drops ratios far from the median when there are at least three.
fn reject_outliers(mut ratios: Vec<f32>) -> Vec<f32> {
    if ratios.len() < 3 {
        return ratios;
    }
    let mut sorted = ratios.clone();
    sorted.sort_by(f32::total_cmp);
    let median = sorted[sorted.len() / 2];
    ratios.retain(|k| (k - median).abs() <= OUTLIER_REL * median);
    ratios
}
