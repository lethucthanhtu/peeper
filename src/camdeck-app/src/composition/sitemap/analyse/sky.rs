//! How much open sky the top of a still shows, a cue that the camera is outdoors (ADR-0073).
//!
//! A sky pixel is bright, bluer than it is red and smooth next to its neighbour. Grey overcast
//! sky is not counted: a white ceiling or wall looks the same, so it says nothing rather than
//! something wrong. A window can still show blue sky, which is why the mount guess never takes
//! sky alone as certain.

use image::RgbImage;

/// Only this top share of the rows is read: where sky shows from a camera that tilts down.
const TOP_BAND: f32 = 1.0 / 3.0;
/// Samples across one row, at most.
const SAMPLES_ACROSS: u32 = 64;
/// Darkest sky pixel, as luma `0..=255`.
const MIN_LUMA: i32 = 110;
/// Blue at least this much above red (and at least as much as green).
const MIN_BLUE_OVER_RED: i32 = 15;
/// Largest luma step to the next sample in the row: sky is smooth.
const MAX_STEP: i32 = 12;

/// Share, `0..=1`, of the samples in the top band of `img` that look like open sky; `None` for a
/// picture too small to say.
pub(crate) fn share(img: &RgbImage) -> Option<f32> {
    let (w, h) = img.dimensions();
    let rows = ((h as f32 * TOP_BAND) as u32).max(1);
    let step = (w / SAMPLES_ACROSS).max(1);
    if w < 2 * step || h == 0 {
        return None;
    }
    let (mut sky, mut all) = (0u32, 0u32);
    for y in (0..rows).step_by(step as usize) {
        for x in (0..w - step).step_by(step as usize) {
            all += 1;
            let [r, g, b] = rgb(img, x, y);
            let next = luma(rgb(img, x + step, y));
            let here = luma([r, g, b]);
            if here >= MIN_LUMA
                && b - r >= MIN_BLUE_OVER_RED
                && b >= g
                && (here - next).abs() <= MAX_STEP
            {
                sky += 1;
            }
        }
    }
    (all > 0).then(|| sky as f32 / all as f32)
}

fn rgb(img: &RgbImage, x: u32, y: u32) -> [i32; 3] {
    img.get_pixel(x, y).0.map(i32::from)
}

/// Integer Rec. 601 luma.
fn luma([r, g, b]: [i32; 3]) -> i32 {
    (299 * r + 587 * g + 114 * b) / 1000
}

#[cfg(test)]
mod tests {
    use image::Rgb;

    use super::*;

    const SKY: Rgb<u8> = Rgb([120, 170, 230]);

    /// A picture whose top `sky_rows` rows are `top` and the rest `ground`.
    fn picture(sky_rows: u32, top: Rgb<u8>, ground: Rgb<u8>) -> RgbImage {
        RgbImage::from_fn(320, 240, |_, y| if y < sky_rows { top } else { ground })
    }

    #[test]
    fn a_band_of_blue_sky_is_counted() {
        let s = share(&picture(80, SKY, Rgb([90, 110, 60]))).expect("a share");
        assert!(s > 0.9, "{s}");
        let half = share(&picture(40, SKY, Rgb([90, 110, 60]))).expect("a share");
        assert!((0.4..0.6).contains(&half), "{half}");
    }

    #[test]
    fn a_room_shows_no_sky() {
        for wall in [
            Rgb([200, 190, 170]),
            Rgb([240, 240, 240]),
            Rgb([60, 60, 70]),
        ] {
            let s = share(&picture(240, wall, wall)).expect("a share");
            assert_eq!(s, 0.0, "{wall:?}");
        }
    }

    #[test]
    fn busy_blue_is_not_sky() {
        let img = RgbImage::from_fn(320, 240, |x, _| {
            if (x / 5) % 2 == 0 {
                SKY
            } else {
                Rgb([40, 60, 120])
            }
        });
        assert!(share(&img).expect("a share") < 0.05);
    }

    #[test]
    fn a_tiny_picture_says_nothing() {
        assert_eq!(share(&RgbImage::new(1, 1)), None);
        assert_eq!(share(&RgbImage::new(10, 0)), None);
    }
}
