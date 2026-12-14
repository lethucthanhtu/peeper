//! The mockup and the shot side by side in one PNG, for the reviewer.

use std::io;
use std::path::Path;

use image::imageops::{self, FilterType};

/// Writes `out`: the mockup PNG at `mockup` on the left, `shot` on the right, the mockup scaled
/// to the shot's size when it differs.
pub(super) fn write(mockup: &Path, shot: &image::RgbImage, out: &Path) -> io::Result<()> {
    let left = image::open(mockup).map_err(io::Error::other)?.to_rgb8();
    let (w, h) = shot.dimensions();
    let left = if left.dimensions() == (w, h) {
        left
    } else {
        imageops::resize(&left, w, h, FilterType::Triangle)
    };
    let mut both = image::RgbImage::new(w * 2, h);
    imageops::replace(&mut both, &left, 0, 0);
    imageops::replace(&mut both, shot, i64::from(w), 0);
    both.save(out).map_err(io::Error::other)
}
