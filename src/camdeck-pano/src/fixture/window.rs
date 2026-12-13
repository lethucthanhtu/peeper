//! A window in the top third of an indoor frame that shows the outdoor scene.

use image::{Rgb, RgbImage};

/// Colour of the window frame and its bar: off-white, not blue.
const FRAME: Rgb<u8> = Rgb([225, 220, 205]);
/// Frame thickness in pixels.
const BORDER: u32 = 4;

/// Copies the outdoor picture into a seeded rectangle of `room` and draws a frame and a centre
/// bar around it. The rectangle lies inside the top third. Both images must be the same size.
pub(super) fn paste(room: &mut RgbImage, outdoor: &RgbImage, seed: u64) {
    let (w, h) = room.dimensions();
    let mut rng = fastrand::Rng::with_seed(seed ^ 0x0005_71D0);
    let width = (f64::from(w) * (0.22 + rng.f64() * 0.08)) as u32;
    let x0 = (f64::from(w) * (0.25 + rng.f64() * 0.3)) as u32;
    let (y0, y1) = (h / 24, h * 28 / 100);
    for y in y0..y1 {
        for x in x0..(x0 + width).min(w) {
            let edge = x - x0 < BORDER
                || x0 + width - x <= BORDER
                || y - y0 < BORDER
                || y1 - y <= BORDER
                || x.abs_diff(x0 + width / 2) < BORDER / 2;
            let px = if edge {
                FRAME
            } else {
                *outdoor.get_pixel(x, y)
            };
            room.put_pixel(x, y, px);
        }
    }
}
