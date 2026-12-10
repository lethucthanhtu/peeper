//! Thumbnail shift estimator for the relative sweep (ADR-0046 section 3c): brute-force
//! normalised cross-correlation of two small greyscale pictures. It has no dependencies, so the
//! app can run it on thumbnails of decoded frames.

/// A small greyscale picture, row-major, one byte per pixel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Thumb {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u8>,
}

impl Thumb {
    /// `None` when `pixels` does not hold `width * height` bytes or the size is zero.
    pub fn new(width: usize, height: usize, pixels: Vec<u8>) -> Option<Self> {
        (width > 0 && height > 0 && pixels.len() == width * height).then_some(Self {
            width,
            height,
            pixels,
        })
    }
}

/// How the content of the second thumbnail sits against the first: `b(x, y)` is `a(x + dx, y +
/// dy)`. A camera that panned right therefore gives a positive `dx`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThumbShift {
    pub dx: i32,
    pub dy: i32,
    /// Normalised cross-correlation at that shift, `-1..=1`.
    pub ncc: f64,
}

/// Smallest share of the picture that must overlap for a shift to count.
const MIN_OVERLAP: f64 = 0.4;
/// Pixels are sampled every `STRIDE` rows and columns to keep the search cheap.
const STRIDE: usize = 2;

/// Searches shifts up to `max_dx_frac` of the width and `max_dy_frac` of the height and returns
/// the one with the best NCC. `None` when the sizes differ, the pictures are flat (no texture to
/// correlate) or no shift overlaps enough.
pub fn thumb_shift(a: &Thumb, b: &Thumb, max_dx_frac: f64, max_dy_frac: f64) -> Option<ThumbShift> {
    if a.width != b.width || a.height != b.height {
        return None;
    }
    let (w, h) = (a.width as i32, a.height as i32);
    let max_dx = (max_dx_frac * f64::from(w)).round() as i32;
    let max_dy = (max_dy_frac * f64::from(h)).round() as i32;
    let mut best: Option<ThumbShift> = None;
    for dy in -max_dy..=max_dy {
        for dx in -max_dx..=max_dx {
            if f64::from((w - dx.abs()) * (h - dy.abs())) < MIN_OVERLAP * f64::from(w * h) {
                continue;
            }
            let Some(ncc) = ncc_at(a, b, dx, dy) else {
                continue;
            };
            if best.is_none_or(|s| ncc > s.ncc) {
                best = Some(ThumbShift { dx, dy, ncc });
            }
        }
    }
    best
}

/// NCC of the overlap of `b(x, y)` and `a(x + dx, y + dy)`.
fn ncc_at(a: &Thumb, b: &Thumb, dx: i32, dy: i32) -> Option<f64> {
    let (w, h) = (a.width as i32, a.height as i32);
    let (x0, x1) = (0.max(-dx), w.min(w - dx));
    let (y0, y1) = (0.max(-dy), h.min(h - dy));
    let (mut n, mut sa, mut sb, mut saa, mut sbb, mut sab) = (0i64, 0i64, 0i64, 0i64, 0i64, 0i64);
    for y in (y0..y1).step_by(STRIDE) {
        for x in (x0..x1).step_by(STRIDE) {
            let pb = i64::from(b.pixels[(y * w + x) as usize]);
            let pa = i64::from(a.pixels[((y + dy) * w + x + dx) as usize]);
            n += 1;
            sa += pa;
            sb += pb;
            saa += pa * pa;
            sbb += pb * pb;
            sab += pa * pb;
        }
    }
    if n == 0 {
        return None;
    }
    let n = n as f64;
    let cov = sab as f64 - sa as f64 * sb as f64 / n;
    let var_a = saa as f64 - (sa as f64).powi(2) / n;
    let var_b = sbb as f64 - (sb as f64).powi(2) / n;
    // A flat patch has no information; refusing it keeps blank walls from "matching" anything.
    if var_a < 1.0 * n || var_b < 1.0 * n {
        return None;
    }
    Some(cov / (var_a * var_b).sqrt())
}

#[cfg(test)]
mod tests;
