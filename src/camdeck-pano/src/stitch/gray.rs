//! Greyscale pictures and the small image operations the stitcher needs: downscale, blur, bilinear
//! sampling and the cylindrical warp that turns a pan into a translation.

use image::RgbImage;

/// A greyscale picture with `f32` pixels in `0..=255`.
#[derive(Clone, Debug)]
pub struct Gray {
    pub width: usize,
    pub height: usize,
    pub data: Vec<f32>,
}

impl Gray {
    pub fn from_rgb(img: &RgbImage) -> Self {
        let data = img
            .pixels()
            .map(|p| 0.299 * f32::from(p[0]) + 0.587 * f32::from(p[1]) + 0.114 * f32::from(p[2]))
            .collect();
        Self {
            width: img.width() as usize,
            height: img.height() as usize,
            data,
        }
    }

    pub fn at(&self, x: usize, y: usize) -> f32 {
        self.data[y * self.width + x]
    }

    /// Bilinear sample; coordinates outside the picture are clamped to its edge.
    pub fn sample(&self, x: f32, y: f32) -> f32 {
        let x = x.clamp(0.0, (self.width - 1) as f32);
        let y = y.clamp(0.0, (self.height - 1) as f32);
        let (x0, y0) = (x.floor() as usize, y.floor() as usize);
        let (x1, y1) = ((x0 + 1).min(self.width - 1), (y0 + 1).min(self.height - 1));
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let top = self.at(x0, y0) * (1.0 - fx) + self.at(x1, y0) * fx;
        let bottom = self.at(x0, y1) * (1.0 - fx) + self.at(x1, y1) * fx;
        top * (1.0 - fy) + bottom * fy
    }

    /// Area-averaged copy that is `width` pixels wide (never enlarges).
    pub fn downscaled_to_width(&self, width: usize) -> Self {
        if width >= self.width || width == 0 {
            return self.clone();
        }
        let scale = self.width as f32 / width as f32;
        let height = ((self.height as f32 / scale).round() as usize).max(1);
        let taps = scale.ceil() as usize;
        let mut data = Vec::with_capacity(width * height);
        for y in 0..height {
            for x in 0..width {
                let mut sum = 0.0;
                for ty in 0..taps {
                    for tx in 0..taps {
                        let sx = (x as f32 + (tx as f32 + 0.5) / taps as f32) * scale - 0.5;
                        let sy = (y as f32 + (ty as f32 + 0.5) / taps as f32) * scale - 0.5;
                        sum += self.sample(sx, sy);
                    }
                }
                data.push(sum / (taps * taps) as f32);
            }
        }
        Self {
            width,
            height,
            data,
        }
    }

    /// Gaussian blur with edge clamping.
    pub fn blurred(&self, sigma: f32) -> Self {
        let radius = (sigma * 3.0).ceil() as i32;
        let mut kernel: Vec<f32> = (-radius..=radius)
            .map(|i| (-((i * i) as f32) / (2.0 * sigma * sigma)).exp())
            .collect();
        let sum: f32 = kernel.iter().sum();
        kernel.iter_mut().for_each(|k| *k /= sum);
        let (w, h) = (self.width as i32, self.height as i32);
        let mut tmp = vec![0.0; self.data.len()];
        for y in 0..h {
            for x in 0..w {
                let mut acc = 0.0;
                for (k, weight) in kernel.iter().enumerate() {
                    let sx = (x + k as i32 - radius).clamp(0, w - 1);
                    acc += weight * self.data[(y * w + sx) as usize];
                }
                tmp[(y * w + x) as usize] = acc;
            }
        }
        let mut out = vec![0.0; self.data.len()];
        for y in 0..h {
            for x in 0..w {
                let mut acc = 0.0;
                for (k, weight) in kernel.iter().enumerate() {
                    let sy = (y + k as i32 - radius).clamp(0, h - 1);
                    acc += weight * tmp[(sy * w + x) as usize];
                }
                out[(y * w + x) as usize] = acc;
            }
        }
        Self {
            width: self.width,
            height: self.height,
            data: out,
        }
    }

    /// The picture re-projected onto a cylinder around its vertical axis for focal length
    /// `focal`. A camera that only pans sees the cylinder shifted sideways, so features match
    /// without the stretching of a flat view. Pixels outside the source repeat its edge.
    pub fn cylindrical(&self, focal: f32) -> Self {
        let half_w = self.width as f32 / 2.0;
        let width = ((2.0 * focal * (half_w / focal).atan()).round() as usize).max(1);
        let (cx_out, cy) = (width as f32 / 2.0, self.height as f32 / 2.0);
        let mut data = Vec::with_capacity(width * self.height);
        for y in 0..self.height {
            let v = y as f32 + 0.5 - cy;
            for x in 0..width {
                let theta = (x as f32 + 0.5 - cx_out) / focal;
                let (sx, sy) = (focal * theta.tan(), v / theta.cos());
                data.push(self.sample(sx + half_w - 0.5, sy + cy - 0.5));
            }
        }
        Self {
            width,
            height: self.height,
            data,
        }
    }
}

/// The rectilinear position, relative to the picture centre, of a point `(u, v)` on the
/// cylinder made by [`Gray::cylindrical`] (also relative to its centre).
pub fn uncylinder(focal: f64, u: f64, v: f64) -> (f64, f64) {
    let theta = u / focal;
    (focal * theta.tan(), v / theta.cos())
}

#[cfg(test)]
mod tests;
