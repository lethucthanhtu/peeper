//! Small greyscale thumbnails of captured frames for the stability check and the relative
//! sweep's shift estimator (ADR-0046 section 3c).

use camdeck_pano::geom::Thumb;

/// Thumbnail width.
pub const THUMB_W: usize = 160;
/// Thumbnail height.
pub const THUMB_H: usize = 90;
/// Mean absolute difference (8-bit levels) under which two probes count as the same still
/// picture.
pub const STILL_DIFF: f64 = 6.0;

/// Layout of a packed pixel buffer.
#[derive(Clone, Copy, Debug)]
pub struct PixelLayout {
    /// Bytes per pixel.
    pub bytes: usize,
    /// Offsets of red, green and blue inside a pixel.
    pub rgb: [usize; 3],
}

impl PixelLayout {
    /// Three bytes, red first.
    pub const RGB: Self = Self {
        bytes: 3,
        rgb: [0, 1, 2],
    };
    /// Four bytes, blue first.
    pub const BGRA: Self = Self {
        bytes: 4,
        rgb: [2, 1, 0],
    };
}

/// Box-averages a `width` x `height` frame down to [`THUMB_W`] x [`THUMB_H`] greyscale. `None`
/// when the buffer is too short or the frame is smaller than the thumbnail.
pub fn thumbnail(width: usize, height: usize, data: &[u8], layout: PixelLayout) -> Option<Thumb> {
    if width < THUMB_W || height < THUMB_H || data.len() < width * height * layout.bytes {
        return None;
    }
    let mut pixels = Vec::with_capacity(THUMB_W * THUMB_H);
    for ty in 0..THUMB_H {
        let (y0, y1) = (ty * height / THUMB_H, (ty + 1) * height / THUMB_H);
        for tx in 0..THUMB_W {
            let (x0, x1) = (tx * width / THUMB_W, (tx + 1) * width / THUMB_W);
            let mut sum = 0u64;
            for y in y0..y1 {
                for x in x0..x1 {
                    let p = (y * width + x) * layout.bytes;
                    let [r, g, b] = layout.rgb.map(|o| u64::from(data[p + o]));
                    // Integer BT.601 luma.
                    sum += (299 * r + 587 * g + 114 * b) / 1000;
                }
            }
            let count = ((y1 - y0) * (x1 - x0)).max(1) as u64;
            pixels.push(u8::try_from(sum / count).unwrap_or(u8::MAX));
        }
    }
    Thumb::new(THUMB_W, THUMB_H, pixels)
}

/// Mean absolute difference of two same-size thumbnails; `None` when the sizes differ.
pub fn mean_abs_diff(a: &Thumb, b: &Thumb) -> Option<f64> {
    if a.width != b.width || a.height != b.height || a.pixels.is_empty() {
        return None;
    }
    let total: u64 = a
        .pixels
        .iter()
        .zip(&b.pixels)
        .map(|(&x, &y)| u64::from(x.abs_diff(y)))
        .sum();
    Some(total as f64 / a.pixels.len() as f64)
}

/// The two probes show the same still picture.
pub fn is_still(a: &Thumb, b: &Thumb) -> bool {
    mean_abs_diff(a, b).is_some_and(|d| d < STILL_DIFF)
}
