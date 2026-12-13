//! The statistics a gate is judged on, read through a list of indices so the bootstrap can
//! resample them.

/// Width of a reliability band (ADR-0078 section 5b).
const BAND_WIDTH: f64 = 0.1;
/// Fewest outcomes a band needs; smaller bands are merged into the next one.
pub const BAND_MIN: usize = 30;

/// Mean of `values` at `idx`; for 0/1 values, a rate.
pub fn mean(values: &[f64], idx: &[usize]) -> f64 {
    if idx.is_empty() {
        return 0.0;
    }
    idx.iter().map(|&i| values[i]).sum::<f64>() / idx.len() as f64
}

/// The nearest-rank `q` quantile of `values` at `idx`, `0 < q <= 1`.
pub fn quantile(values: &[f64], idx: &[usize], q: f64) -> f64 {
    let mut picked: Vec<f64> = idx.iter().map(|&i| values[i]).collect();
    if picked.is_empty() {
        return 0.0;
    }
    picked.sort_by(f64::total_cmp);
    let rank = (q * picked.len() as f64).ceil() as usize;
    picked[rank.clamp(1, picked.len()) - 1]
}

/// One reliability band: its promise (mean confidence), its outcome (share right) and its size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Band {
    /// Mean confidence of the band.
    pub promise: f64,
    /// Share of its outcomes that were right.
    pub observed: f64,
    /// Outcomes in the band.
    pub n: usize,
}

/// Reliability bands 0.1 wide of the 0/1 outcomes `right` with confidences `conf`, read at
/// `idx`. Bands under [`BAND_MIN`] are merged with the next band up; a short top remainder joins
/// the band below it.
pub fn bands(right: &[f64], conf: &[f64], idx: &[usize]) -> Vec<Band> {
    let slots = (1.0 / BAND_WIDTH).round() as usize;
    let mut sums = vec![(0.0, 0.0, 0usize); slots];
    for &i in idx {
        let slot = ((conf[i] / BAND_WIDTH) as usize).min(slots - 1);
        let s = &mut sums[slot];
        *s = (s.0 + conf[i], s.1 + right[i], s.2 + 1);
    }
    let mut merged: Vec<(f64, f64, usize)> = Vec::new();
    let mut open = (0.0, 0.0, 0usize);
    for s in sums.into_iter().filter(|s| s.2 > 0) {
        open = (open.0 + s.0, open.1 + s.1, open.2 + s.2);
        if open.2 >= BAND_MIN {
            merged.push(open);
            open = (0.0, 0.0, 0);
        }
    }
    if open.2 > 0 {
        match merged.last_mut() {
            Some(last) => *last = (last.0 + open.0, last.1 + open.1, last.2 + open.2),
            None => merged.push(open),
        }
    }
    merged
        .into_iter()
        .map(|(c, r, n)| Band {
            promise: c / n as f64,
            observed: r / n as f64,
            n,
        })
        .collect()
}

/// Expected calibration error: the gap between promise and outcome of each band, weighted by
/// the band's size.
pub fn ece(right: &[f64], conf: &[f64], idx: &[usize]) -> f64 {
    let all = idx.len().max(1) as f64;
    bands(right, conf, idx)
        .iter()
        .map(|b| (b.promise - b.observed).abs() * b.n as f64 / all)
        .sum()
}

/// The largest shortfall of a band below its promise among the bands that reach
/// [`BAND_MIN`]; 0 when every band keeps its promise.
pub fn worst_band(right: &[f64], conf: &[f64], idx: &[usize]) -> f64 {
    bands(right, conf, idx)
        .iter()
        .filter(|b| b.n >= BAND_MIN)
        .map(|b| b.promise - b.observed)
        .fold(0.0, f64::max)
}
