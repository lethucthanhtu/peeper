//! Per-frame exposure gains: least squares on the mean brightness of overlaps, with a prior that
//! keeps every gain near 1 (Brown and Lowe).

use super::{Placed, pixel_direction};
use crate::geom::Equirect;
use crate::geom::mat3::solve_linear;
use crate::stitch::StitchError;
use crate::stitch::budget::Budget;

/// Width of the coarse grid the overlaps are measured on.
const COARSE_WIDTH: u32 = 360;
/// Error deviation of an overlap mean and of a gain, in brightness levels and in gain.
const SIGMA_N: f64 = 10.0;
const SIGMA_G: f64 = 0.1;

/// One gain per frame; `1.0` for frames without an overlap.
pub fn compensate(
    frames: &[Placed<'_>],
    eq: &Equirect,
    budget: &Budget,
) -> Result<Vec<f32>, StitchError> {
    let n = frames.len();
    let coarse_h = ((f64::from(COARSE_WIDTH) * f64::from(eq.height) / f64::from(eq.width)).ceil()
        as u32)
        .max(1);
    let grid = Equirect {
        width: COARSE_WIDTH.min(eq.width),
        height: coarse_h.min(eq.height),
        ..*eq
    };
    // sums[i][j]: brightness of frame i summed over the overlap with j; counts[i][j]: samples.
    let mut sums = vec![vec![0.0f64; n]; n];
    let mut counts = vec![vec![0.0f64; n]; n];
    for py in 0..grid.height {
        budget.check()?;
        for px in 0..grid.width {
            let d = pixel_direction(&grid, px, py);
            let seen: Vec<(usize, f64)> = frames
                .iter()
                .enumerate()
                .filter_map(|(k, f)| {
                    f.sample(d)
                        .map(|(c, _)| (k, f64::from(c[0] + c[1] + c[2]) / 3.0))
                })
                .collect();
            for &(i, bi) in &seen {
                for &(j, _) in seen.iter().filter(|(j, _)| *j != i) {
                    sums[i][j] += bi;
                    counts[i][j] += 1.0;
                }
            }
        }
    }
    let mut a = vec![vec![0.0f64; n]; n];
    let mut b = vec![0.0f64; n];
    for i in 0..n {
        for j in i + 1..n {
            let c = counts[i][j];
            if c < 1.0 {
                continue;
            }
            let (mi, mj) = (sums[i][j] / c, sums[j][i] / c);
            let w = c / (SIGMA_N * SIGMA_N);
            a[i][i] += w * mi * mi;
            a[j][j] += w * mj * mj;
            a[i][j] -= w * mi * mj;
            a[j][i] -= w * mi * mj;
            for k in [i, j] {
                a[k][k] += c / (SIGMA_G * SIGMA_G);
                b[k] += c / (SIGMA_G * SIGMA_G);
            }
        }
    }
    for k in 0..n {
        // Frames with no overlap keep gain 1.
        a[k][k] += 1.0 / (SIGMA_G * SIGMA_G);
        b[k] += 1.0 / (SIGMA_G * SIGMA_G);
    }
    let solved = solve_linear(a, b).unwrap_or_else(|| vec![1.0; n]);
    Ok(solved.iter().map(|g| g.clamp(0.5, 2.0) as f32).collect())
}
