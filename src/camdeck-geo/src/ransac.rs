//! Deterministic generic RANSAC (task A2).

/// Robustly fits a model to `samples`, returning it with the indices of its inliers.
///
/// Each of `iters` rounds draws `min` distinct samples with a seeded PRNG, fits a model with
/// `fit` and counts the samples whose `err` is at most `thresh` as inliers. The best model is
/// refitted on its inliers. The same inputs and `seed` always give the same result. `None` when
/// there are fewer than `min` samples or no round produced a model with at least `min` inliers.
pub fn ransac<M, S: Clone>(
    samples: &[S],
    min: usize,
    fit: impl Fn(&[S]) -> Option<M>,
    err: impl Fn(&M, &S) -> f32,
    thresh: f32,
    iters: u32,
    seed: u64,
) -> Option<(M, Vec<usize>)> {
    if min == 0 || samples.len() < min {
        return None;
    }
    let mut rng = SplitMix64(seed);
    let mut indices: Vec<usize> = (0..samples.len()).collect();
    let mut best: Option<(M, Vec<usize>)> = None;
    for _ in 0..iters {
        partial_shuffle(&mut indices, min, &mut rng);
        let subset: Vec<S> = indices[..min].iter().map(|&i| samples[i].clone()).collect();
        let Some(model) = fit(&subset) else { continue };
        let inliers = inliers_of(&model, samples, &err, thresh);
        if inliers.len() >= min && best.as_ref().is_none_or(|b| inliers.len() > b.1.len()) {
            best = Some((model, inliers));
        }
    }
    let (model, inliers) = best?;
    // Refit on all inliers; keep the refit only if it explains at least as many samples.
    let consensus: Vec<S> = inliers.iter().map(|&i| samples[i].clone()).collect();
    if let Some(refit) = fit(&consensus) {
        let refit_inliers = inliers_of(&refit, samples, &err, thresh);
        if refit_inliers.len() >= inliers.len() {
            return Some((refit, refit_inliers));
        }
    }
    Some((model, inliers))
}

/// Indices of the samples whose finite error under `model` is at most `thresh`.
fn inliers_of<M, S>(
    model: &M,
    samples: &[S],
    err: &impl Fn(&M, &S) -> f32,
    thresh: f32,
) -> Vec<usize> {
    (0..samples.len())
        .filter(|&i| {
            let e = err(model, &samples[i]);
            e.is_finite() && e <= thresh
        })
        .collect()
}

/// Moves `count` uniformly chosen distinct elements to the front of `items`.
fn partial_shuffle(items: &mut [usize], count: usize, rng: &mut SplitMix64) {
    for i in 0..count {
        let j = i + rng.below(items.len() - i);
        items.swap(i, j);
    }
}

/// Small seeded PRNG (SplitMix64); the crate takes no `rand` dependency.
struct SplitMix64(u64);

impl SplitMix64 {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform-enough value in `0..n` (`n > 0`); the modulo bias is negligible for sample counts.
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

#[cfg(test)]
mod tests;
