//! Telling day pictures from night and infrared ones (spec 9.2: night frames are skipped).

use camdeck_sitemap::build::Frames;

/// Mean brightness (0..=255) below which a picture counts as night.
const DARK_LUMA: f32 = 40.0;
/// Mean colour spread (0..=255) below which a picture counts as infrared grey.
const GREY_CHROMA: f32 = 6.0;
/// Sample every this many pixels each way; a still is far bigger than the statistics need.
const STRIDE: usize = 8;

/// Whether one decoded picture is usable by day.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    /// Daylight colour.
    Day,
    /// Dark or infrared grey.
    Night,
}

/// Classifies a tightly packed RGB8 picture `width` pixels wide.
pub fn look_of(rgb: &[u8], width: usize) -> Look {
    if width == 0 {
        return Look::Night;
    }
    let (mut luma, mut chroma, mut n) = (0.0f32, 0.0f32, 0u32);
    let row = width * 3;
    for line in rgb.chunks_exact(row).step_by(STRIDE) {
        for px in line.as_chunks::<3>().0.iter().step_by(STRIDE) {
            let (r, g, b) = (f32::from(px[0]), f32::from(px[1]), f32::from(px[2]));
            luma += 0.299 * r + 0.587 * g + 0.114 * b;
            chroma += (r - g).abs() + (g - b).abs();
            n += 1;
        }
    }
    if n == 0 {
        return Look::Night;
    }
    let n = n as f32;
    if luma / n < DARK_LUMA || chroma / n / 2.0 < GREY_CHROMA {
        Look::Night
    } else {
        Look::Day
    }
}

/// Decodes a JPEG and classifies it; `None` when it is not a picture.
pub fn look_of_jpeg(jpeg: &[u8]) -> Option<Look> {
    let img = image::load_from_memory_with_format(jpeg, image::ImageFormat::Jpeg).ok()?;
    let rgb = img.to_rgb8();
    Some(look_of(rgb.as_raw(), rgb.width() as usize))
}

/// What a camera's stills are: day when most of the decodable ones are, night when they are
/// decodable but dark or grey, unavailable when none is a picture.
pub fn classify(stills: &[Vec<u8>]) -> Frames {
    let looks: Vec<Look> = stills.iter().filter_map(|s| look_of_jpeg(s)).collect();
    if looks.is_empty() {
        return Frames::Unavailable;
    }
    let day = looks.iter().filter(|l| **l == Look::Day).count();
    if day * 2 > looks.len() {
        Frames::Day
    } else {
        Frames::Night
    }
}
