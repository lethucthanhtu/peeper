//! The sky share of a camera is the mean over its stills that can say.

use std::io::Cursor;

use super::*;

/// Says the sky share written in the last byte of each still: 255 means "cannot say".
struct ByteSky;

impl Evidence for ByteSky {
    fn find(&self, _jpeg: &[u8], _size: (u32, u32), _appearance: bool) -> Findings {
        Findings::default()
    }

    fn sky(&self, jpeg: &[u8]) -> Option<f32> {
        let last = *jpeg.last()?;
        (last != 255).then(|| f32::from(last) / 100.0)
    }
}

/// A small PNG still with `tag` appended after the image data.
fn still(n: u8, tag: u8) -> (u8, Vec<u8>) {
    let mut bytes = Vec::new();
    image::RgbImage::new(8, 4)
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
        .expect("encode");
    bytes.push(tag);
    (n, bytes)
}

fn cam() -> CameraKey {
    CameraKey("synthetic-cam-0".into())
}

#[test]
fn sky_is_the_mean_of_the_stills_that_can_say() {
    let stills = [still(0, 20), still(1, 255), still(2, 60)];
    let out = analyse(&cam(), &stills, &ByteSky, false).expect("analysed");
    let sky = out.sky.expect("two stills said");
    assert!((sky - 0.4).abs() < 1e-6, "{sky}");
}

#[test]
fn sky_is_unknown_when_no_still_can_say() {
    let stills = [still(0, 255)];
    let out = analyse(&cam(), &stills, &ByteSky, false).expect("analysed");
    assert_eq!(out.sky, None);
}
