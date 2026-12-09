//! Calibration inputs of one camera: vertical poles and standing people, as pixels only.

use super::rng::Rng;
use super::view::{image_size, raised_pixel};
use super::yard::Yard;
use super::{PERSON_HEIGHT_M, POLE_HEIGHT_M};
use crate::camera::PinholeCamera;

/// Stream tag mixed into the seed of the frame generator.
const FRAME_STREAM: u64 = 0x71C4_E003;
/// Poles per camera.
const POLES: usize = 8;
/// People per camera.
const PEOPLE: usize = 24;
/// Placement attempts per item before giving up on it.
const ATTEMPTS: usize = 200;
/// Nearest and farthest ground distance ahead of the camera for placed items, in metres.
const DEPTH_M: (f32, f32) = (5.0, 20.0);
/// Largest sideways position as a fraction of the distance ahead.
const SPREAD: f32 = 0.5;

/// What one camera could extract from a still image of the yard (no pixels).
#[derive(Clone, Debug, PartialEq)]
pub struct SynthFrame {
    /// Vertical poles as image segments `(base, top)` in pixels.
    pub lines: Vec<([f32; 2], [f32; 2])>,
    /// Standing people as `(foot, head)` pixel pairs.
    pub people: Vec<([f32; 2], [f32; 2])>,
}

/// Noise-free calibration inputs for camera `cam`: poles 1.5 m tall (low enough to stay in view of a camera mounted just above them) and people 1.7 m tall at
/// seeded positions in view. Empty for an unknown camera. Add noise and outliers in the test.
pub fn ground_frame(yard: &Yard, cam: usize) -> SynthFrame {
    let Some((lens, _, _)) = yard.cameras.get(cam) else {
        return SynthFrame {
            lines: Vec::new(),
            people: Vec::new(),
        };
    };
    let mut rng = Rng::new(yard.seed ^ FRAME_STREAM ^ (cam as u64 + 1).wrapping_mul(0x9E37));
    SynthFrame {
        lines: place(lens, POLES, POLE_HEIGHT_M, &mut rng),
        people: place(lens, PEOPLE, PERSON_HEIGHT_M, &mut rng),
    }
}

/// Up to `count` upright items of `up_m` metres at random ground points, as `(base, top)` pixels
/// that are both inside the image.
fn place(
    lens: &PinholeCamera,
    count: usize,
    up_m: f32,
    rng: &mut Rng,
) -> Vec<([f32; 2], [f32; 2])> {
    let (w, h) = image_size(lens);
    let inside = |p: [f32; 2]| (0.0..w).contains(&p[0]) && (0.0..h).contains(&p[1]);
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        for _ in 0..ATTEMPTS {
            let y = rng.range(DEPTH_M.0, DEPTH_M.1);
            let local = [rng.range(-SPREAD, SPREAD) * y, y];
            let (Some(base), Some(top)) =
                (lens.ground_to_image(local), raised_pixel(lens, local, up_m))
            else {
                continue;
            };
            if inside(base) && inside(top) {
                out.push((base, top));
                break;
            }
        }
    }
    out
}
