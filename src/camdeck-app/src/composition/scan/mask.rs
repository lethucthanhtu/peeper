//! Hides people and vehicles in a scan frame before anything is written (ADR-0046 section 6).
//!
//! The frame is searched, every box is grown by [`PAD`] of its size on each side and filled
//! grey in memory. Only then may the caller encode it. When the search fails the frame is not
//! touched and the caller must drop it.

use std::time::Instant;

use camdeck_pano::manifest::{MaskBox, MaskClass};
use image::RgbImage;

use crate::detect::privacy::{MaskDetector, PrivacyError};
use crate::detect::{Bgra, Class, Detection};

/// Share of a box's width or height added on each side before it is filled.
pub(super) const PAD: f32 = 0.15;
/// The fill colour, #808080.
pub(super) const GREY: [u8; 3] = [0x80, 0x80, 0x80];

/// Searches `frame` and fills every person and vehicle grey. Returns the filled rectangles
/// for the manifest. On an error `frame` is left as it was and must not be saved.
pub(super) fn mask_frame(
    detector: &mut dyn MaskDetector,
    frame: &mut RgbImage,
    deadline: Instant,
) -> Result<Vec<MaskBox>, PrivacyError> {
    let (w, h) = (frame.width() as usize, frame.height() as usize);
    if w == 0 || h == 0 {
        return Err(PrivacyError::BadFrame);
    }
    let bgra = to_bgra(frame);
    let view = Bgra {
        width: w,
        height: h,
        stride: w * 4,
        data: &bgra,
    };
    let found = detector.detect_now(&view, deadline)?;
    Ok(found.iter().filter_map(|d| fill(frame, d)).collect())
}

/// The frame as tightly packed BGRA, the detector's input layout.
fn to_bgra(frame: &RgbImage) -> Vec<u8> {
    let (pixels, _) = frame.as_raw().as_chunks::<3>();
    pixels
        .iter()
        .flat_map(|&[r, g, b]| [b, g, r, 255])
        .collect()
}

/// Grows `d` by [`PAD`], fills it grey and returns it in frame fractions. Edges round
/// outward, so the filled area only ever grows. `None` for a class that is not hidden.
fn fill(frame: &mut RgbImage, d: &Detection) -> Option<MaskBox> {
    let class = match d.class {
        Class::Person => MaskClass::Person,
        Class::Vehicle => MaskClass::Vehicle,
        Class::Animal | Class::Motion => return None,
    };
    let (fw, fh) = (frame.width(), frame.height());
    let r = d.rect;
    let (pw, ph) = ((r.x1 - r.x0) * PAD, (r.y1 - r.y0) * PAD);
    let lo = |v: f32, len: u32| ((v.clamp(0.0, 1.0) * len as f32).floor() as u32).min(len - 1);
    let hi = |v: f32, len: u32, start: u32| {
        ((v.clamp(0.0, 1.0) * len as f32).ceil() as u32).clamp(start + 1, len)
    };
    let (x0, y0) = (lo(r.x0 - pw, fw), lo(r.y0 - ph, fh));
    let (x1, y1) = (hi(r.x1 + pw, fw, x0), hi(r.y1 + ph, fh, y0));
    for y in y0..y1 {
        for x in x0..x1 {
            frame.put_pixel(x, y, image::Rgb(GREY));
        }
    }
    let f = |v: u32, len: u32| f64::from(v) / f64::from(len);
    Some(MaskBox {
        x: f(x0, fw),
        y: f(y0, fh),
        w: f(x1 - x0, fw),
        h: f(y1 - y0, fh),
        class,
    })
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::super::stub::Stub;
    use super::*;
    use crate::detect::NormRect;

    fn person(x0: f32, y0: f32, x1: f32, y1: f32) -> Detection {
        Detection {
            rect: NormRect::new(x0, y0, x1, y1),
            class: Class::Person,
            score: 0.3,
        }
    }

    fn red(w: u32, h: u32) -> RgbImage {
        RgbImage::from_pixel(w, h, image::Rgb([200, 0, 0]))
    }

    fn deadline() -> Instant {
        Instant::now() + Duration::from_secs(3)
    }

    #[test]
    fn a_person_is_filled_grey_with_padding() {
        let mut img = red(100, 100);
        let mut d = Stub(Ok(vec![person(0.4, 0.4, 0.6, 0.6)]));
        let masks = mask_frame(&mut d, &mut img, deadline()).expect("masked");
        assert_eq!(masks.len(), 1);
        let m = masks[0];
        assert_eq!(m.class, MaskClass::Person);
        // 20 px box, 3 px padding on each side, edges rounded outward by at most a pixel.
        assert!(
            (m.x - 0.37).abs() <= 0.011 && (m.w - 0.26).abs() <= 0.021,
            "{m:?}"
        );
        for p in 37..63 {
            assert_eq!(img.get_pixel(p, p).0, GREY, "{p}");
        }
        assert_eq!(img.get_pixel(35, 50).0, [200, 0, 0]);
        assert_eq!(img.get_pixel(64, 50).0, [200, 0, 0]);
    }

    #[test]
    fn padding_stops_at_the_frame_edge() {
        let mut img = red(50, 40);
        let mut d = Stub(Ok(vec![person(0.0, 0.0, 1.0, 1.0)]));
        let masks = mask_frame(&mut d, &mut img, deadline()).expect("masked");
        assert_eq!(
            (masks[0].x, masks[0].y, masks[0].w, masks[0].h),
            (0.0, 0.0, 1.0, 1.0)
        );
        assert!(img.pixels().all(|p| p.0 == GREY));
    }

    #[test]
    fn animals_are_not_masked() {
        let mut img = red(10, 10);
        let mut animal = person(0.0, 0.0, 1.0, 1.0);
        animal.class = Class::Animal;
        let masks = mask_frame(&mut Stub(Ok(vec![animal])), &mut img, deadline()).expect("ok");
        assert!(masks.is_empty());
        assert!(img.pixels().all(|p| p.0 == [200, 0, 0]));
    }

    #[test]
    fn a_failed_search_leaves_the_frame_and_reports_the_error() {
        let mut img = red(10, 10);
        let res = mask_frame(&mut Stub(Err(PrivacyError::Deadline)), &mut img, deadline());
        assert_eq!(res, Err(PrivacyError::Deadline));
    }
}
