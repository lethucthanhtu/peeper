//! Corner detection (FAST9) and binary descriptors (BRIEF-256) on a cylindrical warp of the
//! registration picture (ADR-0046 section 4, steps 2).
//!
//! Matching on the cylinder keeps the descriptors similar between neighbouring frames of a
//! sweep: a pan is a plain sideways shift there, with none of the stretching a flat view has at
//! its edges. Positions are mapped back to flat, centred picture coordinates before they leave
//! this module, so everything downstream works on one coordinate system.

use super::gray::{Gray, uncylinder};
use crate::manifest::MaskBox;

/// A located binary descriptor. `pos` is in centred pixels of the registration picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Feature {
    pub pos: [f64; 2],
    pub desc: [u64; 4],
}

/// Detector settings.
#[derive(Clone, Copy, Debug)]
pub struct FeatureConfig {
    /// Intensity difference for FAST.
    pub threshold: f32,
    /// Corners kept per grid cell (8 x 6 cells).
    pub per_cell: usize,
    /// Pixels at the picture border where no feature is taken.
    pub border: usize,
}

impl Default for FeatureConfig {
    fn default() -> Self {
        Self {
            threshold: 12.0,
            per_cell: 24,
            border: 16,
        }
    }
}

const GRID: (usize, usize) = (8, 6);
const PATCH_RADIUS: i32 = 15;
const BRIEF_SEED: u64 = 0xB41EF;

const CIRCLE: [(i32, i32); 16] = [
    (0, -3),
    (1, -3),
    (2, -2),
    (3, -1),
    (3, 0),
    (3, 1),
    (2, 2),
    (1, 3),
    (0, 3),
    (-1, 3),
    (-2, 2),
    (-3, 1),
    (-3, 0),
    (-3, -1),
    (-2, -2),
    (-1, -3),
];

/// Features of one frame. `gray` is the registration picture; `focal` its focal length in
/// pixels (a prior is enough, see the module notes); `masks` are normalised rectangles to skip.
pub fn extract(gray: &Gray, focal: f32, masks: &[MaskBox], cfg: &FeatureConfig) -> Vec<Feature> {
    let cyl = gray.cylindrical(focal);
    let soft = cyl.blurred(2.0);
    let pairs = brief_pairs();
    let (cw, ch) = (cyl.width as f64, cyl.height as f64);
    let (flat_w, flat_h) = (gray.width as f64, gray.height as f64);
    let mut out = Vec::new();
    for (x, y) in corners(&cyl, cfg) {
        let (u, v) = (x as f64 + 0.5 - cw / 2.0, y as f64 + 0.5 - ch / 2.0);
        let (px, py) = uncylinder(f64::from(focal), u, v);
        let (nx, ny) = ((px + flat_w / 2.0) / flat_w, (py + flat_h / 2.0) / flat_h);
        let margin = cfg.border as f64;
        let inside = px.abs() < flat_w / 2.0 - margin && py.abs() < flat_h / 2.0 - margin;
        if !inside || masks.iter().any(|m| m.contains(nx, ny)) {
            continue;
        }
        out.push(Feature {
            pos: [px, py],
            desc: describe(&soft, x, y, &pairs),
        });
    }
    out
}

/// FAST9 corners with 3 x 3 non-maximum suppression, the strongest `per_cell` of each grid cell.
fn corners(img: &Gray, cfg: &FeatureConfig) -> Vec<(usize, usize)> {
    let (w, h) = (img.width, img.height);
    let lo = (PATCH_RADIUS as usize + 1).max(cfg.border);
    if w <= 2 * lo || h <= 2 * lo {
        return Vec::new();
    }
    let mut score = vec![0.0f32; w * h];
    for y in lo..h - lo {
        for x in lo..w - lo {
            score[y * w + x] = fast_score(img, x, y, cfg.threshold);
        }
    }
    let mut cells: Vec<Vec<(f32, usize, usize)>> = vec![Vec::new(); GRID.0 * GRID.1];
    for y in lo..h - lo {
        for x in lo..w - lo {
            let s = score[y * w + x];
            if s <= 0.0 || !is_local_max(&score, w, x, y, s) {
                continue;
            }
            let cell = (y * GRID.1 / h) * GRID.0 + x * GRID.0 / w;
            cells[cell].push((s, x, y));
        }
    }
    let mut out = Vec::new();
    for mut cell in cells {
        cell.sort_by(|a, b| b.0.total_cmp(&a.0));
        out.extend(cell.into_iter().take(cfg.per_cell).map(|(_, x, y)| (x, y)));
    }
    out
}

fn is_local_max(score: &[f32], w: usize, x: usize, y: usize, s: f32) -> bool {
    (-1i32..=1).all(|dy| {
        (-1i32..=1).all(|dx| {
            let i = (y as i32 + dy) as usize * w + (x as i32 + dx) as usize;
            (dx == 0 && dy == 0) || score[i] <= s
        })
    })
}

/// Zero for a non-corner; otherwise the summed contrast of the arc (at least 9 contiguous
/// circle pixels all brighter or all darker than the centre by `t`).
fn fast_score(img: &Gray, x: usize, y: usize, t: f32) -> f32 {
    let c = img.at(x, y);
    let diffs: [f32; 16] = core::array::from_fn(|i| {
        let (dx, dy) = CIRCLE[i];
        img.at((x as i32 + dx) as usize, (y as i32 + dy) as usize) - c
    });
    [1.0f32, -1.0]
        .into_iter()
        .map(|sign| arc_score(&diffs, sign, t))
        .fold(0.0, f32::max)
}

fn arc_score(diffs: &[f32; 16], sign: f32, t: f32) -> f32 {
    let hit = |i: usize| diffs[i % 16] * sign > t;
    // Starting just after a miss, so a run cannot be split by the array end.
    let Some(start) = (0..16).find(|&i| !hit(i)) else {
        return 0.0;
    };
    let (mut run, mut best, mut sum, mut best_sum) = (0, 0, 0.0f32, 0.0f32);
    for k in 1..=16 {
        let i = start + k;
        if hit(i) {
            run += 1;
            sum += diffs[i % 16].abs() - t;
            if run > best {
                best = run;
                best_sum = sum;
            }
        } else {
            run = 0;
            sum = 0.0;
        }
    }
    if best >= 9 { best_sum } else { 0.0 }
}

/// 256 fixed sample pairs inside the patch, roughly Gaussian around the centre.
fn brief_pairs() -> Vec<[i8; 4]> {
    let mut rng = fastrand::Rng::with_seed(BRIEF_SEED);
    let mut coord = move || {
        let g = (rng.f32() + rng.f32() + rng.f32() + rng.f32() - 2.0) / 2.0 * 1.6;
        (g * PATCH_RADIUS as f32 * 0.7)
            .round()
            .clamp(-(PATCH_RADIUS as f32), PATCH_RADIUS as f32) as i8
    };
    (0..256)
        .map(|_| [coord(), coord(), coord(), coord()])
        .collect()
}

fn describe(img: &Gray, x: usize, y: usize, pairs: &[[i8; 4]]) -> [u64; 4] {
    let mut desc = [0u64; 4];
    for (i, p) in pairs.iter().enumerate() {
        let a = img.at(
            (x as i32 + i32::from(p[0])) as usize,
            (y as i32 + i32::from(p[1])) as usize,
        );
        let b = img.at(
            (x as i32 + i32::from(p[2])) as usize,
            (y as i32 + i32::from(p[3])) as usize,
        );
        if a < b {
            desc[i / 64] |= 1 << (i % 64);
        }
    }
    desc
}

/// Number of differing bits.
pub fn hamming(a: &[u64; 4], b: &[u64; 4]) -> u32 {
    a.iter().zip(b).map(|(x, y)| (x ^ y).count_ones()).sum()
}

#[cfg(test)]
mod tests;
