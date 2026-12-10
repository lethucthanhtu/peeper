//! The synthetic equirectangular scene.

use image::{Rgb, RgbImage};

/// A 360 x 180 degree equirectangular test scene.
#[derive(Clone, Debug)]
pub struct Panorama {
    image: RgbImage,
}

/// Lattice cells across the full width per noise octave, with each octave's amplitude. Every
/// count divides the usual widths, so the left and right edges meet without a seam.
const OCTAVES: [(u32, f32); 5] = [(8, 55.0), (24, 40.0), (72, 30.0), (200, 25.0), (600, 20.0)];
const SHAPES: usize = 4000;

impl Panorama {
    /// A deterministic scene: the same `seed`, `width` and `height` always give the same pixels.
    /// `width` should be a multiple of 600 and about twice `height`.
    pub fn generate(seed: u64, width: u32, height: u32) -> Self {
        let mut image = RgbImage::from_fn(width, height, |x, y| {
            let sky = 1.0 - y as f32 / height as f32;
            let mut px = [0.0f32; 3];
            for (c, out) in px.iter_mut().enumerate() {
                let mut v = 90.0 + 50.0 * (sky - 0.5);
                for (k, &(cells, amp)) in OCTAVES.iter().enumerate() {
                    let salt = seed ^ ((c as u64) << 8) ^ k as u64;
                    let cell = f64::from(width) / f64::from(cells);
                    v += amp
                        * (lattice_noise(salt, f64::from(x) / cell, f64::from(y) / cell, cells)
                            - 0.5);
                }
                *out = v;
            }
            Rgb(px.map(|v| v.clamp(0.0, 255.0) as u8))
        });
        paint_shapes(&mut image, seed);
        Self { image }
    }

    /// The pixels.
    pub fn image(&self) -> &RgbImage {
        &self.image
    }

    /// Bilinear colour in the direction `(yaw, pitch)` degrees. Yaw wraps around.
    pub fn sample(&self, yaw_deg: f64, pitch_deg: f64) -> [f32; 3] {
        let (w, h) = (self.image.width() as i64, self.image.height() as i64);
        let px = (yaw_deg + 180.0) / 360.0 * w as f64 - 0.5;
        let py = (90.0 - pitch_deg) / 180.0 * h as f64 - 0.5;
        let (x0, y0) = (px.floor(), py.floor());
        let (fx, fy) = ((px - x0) as f32, (py - y0) as f32);
        let at = |x: i64, y: i64| {
            self.image
                .get_pixel(x.rem_euclid(w) as u32, y.clamp(0, h - 1) as u32)
                .0
        };
        let (x0, y0) = (x0 as i64, y0 as i64);
        let (a, b, c, d) = (
            at(x0, y0),
            at(x0 + 1, y0),
            at(x0, y0 + 1),
            at(x0 + 1, y0 + 1),
        );
        core::array::from_fn(|i| {
            let top = f32::from(a[i]) * (1.0 - fx) + f32::from(b[i]) * fx;
            let bottom = f32::from(c[i]) * (1.0 - fx) + f32::from(d[i]) * fx;
            top * (1.0 - fy) + bottom * fy
        })
    }
}

/// Hash of a lattice point to `0..1`.
fn hash01(salt: u64, x: i64, y: i64) -> f32 {
    let mut h = salt
        ^ (x as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (y as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    h ^= h >> 33;
    h = h.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
    h ^= h >> 33;
    (h >> 40) as f32 / (1u64 << 24) as f32
}

/// Smoothly interpolated value noise; the lattice wraps every `wrap` cells along x.
fn lattice_noise(salt: u64, x: f64, y: f64, wrap: u32) -> f32 {
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (smooth((x - x0) as f32), smooth((y - y0) as f32));
    let (xi, yi) = (x0 as i64, y0 as i64);
    let w = i64::from(wrap);
    let at = |dx: i64, dy: i64| hash01(salt, (xi + dx).rem_euclid(w), yi + dy);
    let top = at(0, 0) * (1.0 - fx) + at(1, 0) * fx;
    let bottom = at(0, 1) * (1.0 - fx) + at(1, 1) * fx;
    top * (1.0 - fy) + bottom * fy
}

fn smooth(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

/// Hard-edged rectangles and ellipses in random colours: corners for the feature detector.
fn paint_shapes(image: &mut RgbImage, seed: u64) {
    let mut rng = fastrand::Rng::with_seed(seed ^ 0x5EED);
    let (w, h) = (image.width() as i32, image.height() as i32);
    for _ in 0..SHAPES {
        let (cx, cy) = (rng.i32(0..w), rng.i32(h / 8..h - h / 8));
        let (rx, ry) = (rng.i32(3..16), rng.i32(3..16));
        let color = Rgb([rng.u8(..), rng.u8(..), rng.u8(..)]);
        let ellipse = rng.bool();
        for y in (cy - ry).max(0)..(cy + ry).min(h) {
            for x in cx - rx..cx + rx {
                let (dx, dy) = (
                    f64::from(x - cx) / f64::from(rx),
                    f64::from(y - cy) / f64::from(ry),
                );
                if !ellipse || dx * dx + dy * dy <= 1.0 {
                    image.put_pixel(x.rem_euclid(w) as u32, y as u32, color);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
