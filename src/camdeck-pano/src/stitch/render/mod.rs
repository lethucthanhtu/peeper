//! Panorama rendering (ADR-0046 section 4, steps 9 and 10): equirectangular projection, per-frame
//! gain compensation and feathered blending.

mod gain;
mod layout;

use image::{Rgb, RgbImage};

use super::StitchError;
use super::budget::Budget;
use crate::geom::Equirect;
use crate::geom::frame::direction;
use crate::geom::mat3::{self, Mat3, Vec3};

pub use layout::plan_layout;

/// Colour of pixels no frame covers.
const EMPTY: Rgb<u8> = Rgb([128, 128, 128]);

/// A frame ready to be sampled: its picture, camera-to-world rotation and focal length.
pub struct Placed<'a> {
    pub image: &'a RgbImage,
    pub rotation: Mat3,
    pub focal: f64,
}

impl Placed<'_> {
    /// The colour seen along the world direction `d` and its feather weight (distance to the
    /// nearest edge in pixels), or `None` when `d` is outside the picture.
    fn sample(&self, d: Vec3) -> Option<([f32; 3], f32)> {
        let local = mat3::mul_vec(&mat3::transpose(&self.rotation), d);
        if local[2] <= 1e-6 {
            return None;
        }
        let (w, h) = (
            f64::from(self.image.width()),
            f64::from(self.image.height()),
        );
        let x = local[0] / local[2] * self.focal + w / 2.0 - 0.5;
        let y = local[1] / local[2] * self.focal + h / 2.0 - 0.5;
        if x < 0.0 || y < 0.0 || x > w - 1.0 || y > h - 1.0 {
            return None;
        }
        let edge = (x + 0.5).min(w - 0.5 - x).min(y + 0.5).min(h - 0.5 - y) as f32;
        Some((bilinear(self.image, x as f32, y as f32), edge.max(0.01)))
    }
}

fn bilinear(img: &RgbImage, x: f32, y: f32) -> [f32; 3] {
    let (x0, y0) = (x.floor() as u32, y.floor() as u32);
    let (x1, y1) = (
        (x0 + 1).min(img.width() - 1),
        (y0 + 1).min(img.height() - 1),
    );
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let at = |px: u32, py: u32| img.get_pixel(px, py).0;
    let (a, b, c, d) = (at(x0, y0), at(x1, y0), at(x0, y1), at(x1, y1));
    core::array::from_fn(|i| {
        let top = f32::from(a[i]) * (1.0 - fx) + f32::from(b[i]) * fx;
        let bottom = f32::from(c[i]) * (1.0 - fx) + f32::from(d[i]) * fx;
        top * (1.0 - fy) + bottom * fy
    })
}

/// The world direction of pixel `(px, py)` of `eq`.
fn pixel_direction(eq: &Equirect, px: u32, py: u32) -> Vec3 {
    let yaw = eq.yaw_min_deg + (f64::from(px) + 0.5) * eq.deg_per_px_x();
    let pitch = eq.pitch_max_deg - (f64::from(py) + 0.5) * eq.deg_per_px_y();
    direction(yaw, pitch)
}

/// Renders the panorama of `frames` over `eq`, applying gain compensation. Pixels that no frame
/// covers are mid grey, and so is everything inside `grey_rects` (in panorama degrees).
pub fn render(
    frames: &[Placed<'_>],
    eq: &Equirect,
    grey_rects: &[crate::manifest::AngleRect],
    budget: &Budget,
) -> Result<RgbImage, StitchError> {
    let gains = gain::compensate(frames, eq, budget)?;
    let mut out = RgbImage::new(eq.width, eq.height);
    for py in 0..eq.height {
        if py % 64 == 0 {
            budget.check()?;
        }
        for px in 0..eq.width {
            let d = pixel_direction(eq, px, py);
            let (mut sum, mut weight) = ([0.0f32; 3], 0.0f32);
            for (f, g) in frames.iter().zip(&gains) {
                if let Some((c, w)) = f.sample(d) {
                    for k in 0..3 {
                        sum[k] += c[k] * g * w;
                    }
                    weight += w;
                }
            }
            let covered = weight > 0.0;
            out.put_pixel(
                px,
                py,
                if covered {
                    Rgb(sum.map(|s| (s / weight).clamp(0.0, 255.0) as u8))
                } else {
                    EMPTY
                },
            );
        }
    }
    grey_out(&mut out, eq, grey_rects);
    Ok(out)
}

/// Fills the exclusion rectangles with mid grey.
fn grey_out(img: &mut RgbImage, eq: &Equirect, rects: &[crate::manifest::AngleRect]) {
    for rect in rects {
        for py in 0..eq.height {
            let pitch = eq.pitch_max_deg - (f64::from(py) + 0.5) * eq.deg_per_px_y();
            for px in 0..eq.width {
                let yaw = crate::geom::equirect::wrap_deg(
                    eq.yaw_min_deg + (f64::from(px) + 0.5) * eq.deg_per_px_x(),
                );
                if rect.contains(yaw, pitch) {
                    img.put_pixel(px, py, EMPTY);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
