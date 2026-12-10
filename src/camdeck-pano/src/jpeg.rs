//! JPEG encoding shared by the stitcher (panorama files) and the synthetic scan writer.

use image::codecs::jpeg::JpegEncoder;
use image::{ImageEncoder, RgbImage};

/// Encodes `img` as a JPEG of the given quality (1 to 100).
pub(crate) fn encode(img: &RgbImage, quality: u8) -> Result<Vec<u8>, image::ImageError> {
    let mut bytes = Vec::new();
    JpegEncoder::new_with_quality(&mut bytes, quality).write_image(
        img.as_raw(),
        img.width(),
        img.height(),
        image::ExtendedColorType::Rgb8,
    )?;
    Ok(bytes)
}
