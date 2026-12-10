//! Descriptor matching: nearest neighbour by Hamming distance with a ratio test and a
//! cross-check (ADR-0046 section 4, step 3).

use super::features::{Feature, hamming};

/// Lowe ratio: the best match must be clearly better than the second best.
pub const RATIO: f32 = 0.8;
/// Matches worse than this many differing bits (of 256) are never kept.
const MAX_DISTANCE: u32 = 90;

/// Indices `(a, b)` of mutually best matches that pass the ratio test.
pub fn match_features(a: &[Feature], b: &[Feature]) -> Vec<(usize, usize)> {
    let forward = best_two(a, b);
    let backward = best_two(b, a);
    forward
        .iter()
        .enumerate()
        .filter_map(|(i, f)| {
            let (j, d1, d2) = (*f)?;
            let passes = d1 <= MAX_DISTANCE && (d1 as f32) < RATIO * d2 as f32;
            let mutual = backward[j].is_some_and(|(back, ..)| back == i);
            (passes && mutual).then_some((i, j))
        })
        .collect()
}

/// For each feature of `from`: the nearest feature of `to`, its distance and the second
/// distance. `None` when `to` has fewer than two features.
fn best_two(from: &[Feature], to: &[Feature]) -> Vec<Option<(usize, u32, u32)>> {
    from.iter()
        .map(|f| {
            let (mut best, mut d1, mut d2) = (usize::MAX, u32::MAX, u32::MAX);
            for (j, t) in to.iter().enumerate() {
                let d = hamming(&f.desc, &t.desc);
                if d < d1 {
                    (d2, d1, best) = (d1, d, j);
                } else if d < d2 {
                    d2 = d;
                }
            }
            (best != usize::MAX && d2 != u32::MAX).then_some((best, d1, d2))
        })
        .collect()
}

#[cfg(test)]
mod tests;
