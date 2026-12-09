//! Walkers on the route, seen through every camera as noisy image boxes.

use super::PERSON_HEIGHT_M;
use super::geom::{right, route_at, route_length, to_local};
use super::rng::Rng;
use super::view::{Sight, image_size, raised_pixel, sight};
use super::yard::Yard;

/// Stream tag mixed into the seed of the walk generator.
const WALK_STREAM: u64 = 0x3A17_B002;
/// Stream tag of the clothing colours and the camera light, kept apart from the walk stream so
/// adding colour left every box and drop-out as it was.
const LOOK_STREAM: u64 = 0x6C0F_7E11;
/// Largest change of one colour channel a camera's light makes.
pub(super) const LIGHT_DRIFT: u8 = 12;
/// Fraction of detections the detector misses.
const DROPOUT: f32 = 0.05;
/// Largest relative error of a box edge or size.
const BOX_NOISE: f32 = 0.02;
/// Box width as a fraction of box height for a standing person.
const ASPECT: f32 = 0.3;
/// Walking speed range of a walker in metres per second.
const SPEED_MPS: (f32, f32) = (1.1, 1.5);
/// Largest sideways offset of a walker from the route centre line in metres.
const LATERAL_M: f32 = 1.0;

/// What a detection is a detection of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SynthClass {
    /// A walking person.
    Person,
}

/// One detection in one camera's image.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SynthDetection {
    /// Index of the camera in [`Yard::cameras`].
    pub cam: usize,
    /// Time in seconds since the start of the walk; a whole multiple of `1 / fps`.
    pub t_s: f32,
    /// Box `[x, y, width, height]` in pixels, inside the image.
    pub rect: [f32; 4],
    /// What was detected.
    pub class: SynthClass,
    /// Which walker it is (the walker's index): the same id in two cameras is a true hand-off.
    pub track_truth: u32,
    /// Main clothing colour `[r, g, b]` as this camera sees it: the walker's own colour shifted a
    /// little by the camera's light.
    pub colour: [u8; 3],
}

/// One person walking the route once.
struct Walker {
    start_s: f32,
    speed: f32,
    reverse: bool,
    lateral: f32,
}

/// Walks `walkers` people along the yard's route and returns what every camera detects, `fps`
/// frames per second for `secs` seconds, ordered by time then walker then camera.
///
/// Each walker starts at a random time in the first half of the walk, walks the whole route once
/// (either way) at 1.1 to 1.5 m/s, and is detected in a camera whenever the feet are in view and
/// not hidden. Boxes carry up to 2 % noise and 5 % of detections are dropped.
pub fn walk(yard: &Yard, walkers: usize, fps: f32, secs: f32, seed: u64) -> Vec<SynthDetection> {
    if !(fps.is_finite() && fps > 0.0 && secs.is_finite() && secs > 0.0) || yard.route.len() < 2 {
        return Vec::new();
    }
    let mut rng = Rng::new(seed ^ WALK_STREAM);
    let crowd: Vec<Walker> = (0..walkers)
        .map(|_| Walker {
            start_s: rng.range(0.0, secs * 0.5),
            speed: rng.range(SPEED_MPS.0, SPEED_MPS.1),
            reverse: rng.chance(0.5),
            lateral: rng.range(-LATERAL_M, LATERAL_M),
        })
        .collect();
    let mut looks = Rng::new(seed ^ LOOK_STREAM);
    let colours = clothing(&mut looks, walkers);
    let light: Vec<[i16; 3]> = yard
        .cameras
        .iter()
        .map(|_| {
            let mut shift =
                || (looks.unit() * f32::from(2 * LIGHT_DRIFT + 1)) as i16 - i16::from(LIGHT_DRIFT);
            [shift(), shift(), shift()]
        })
        .collect();
    let length = route_length(&yard.route);
    let mut out = Vec::new();
    for frame in 0..(secs * fps).floor() as usize {
        let t = frame as f32 / fps;
        for (id, w) in crowd.iter().enumerate() {
            let walked = w.speed * (t - w.start_s);
            if walked < 0.0 || walked > length {
                continue;
            }
            let s = if w.reverse { length - walked } else { walked };
            let (centre, heading) = route_at(&yard.route, s);
            let side = right(heading);
            let foot = [
                centre[0] + side[0] * w.lateral,
                centre[1] + side[1] * w.lateral,
            ];
            for (cam, entry) in yard.cameras.iter().enumerate() {
                if sight(entry, foot, &yard.obstacles) != Sight::Seen || rng.chance(DROPOUT) {
                    continue;
                }
                let local = to_local(entry.1, entry.2, foot);
                if let Some(rect) = person_box(&entry.0, local, &mut rng) {
                    out.push(SynthDetection {
                        cam,
                        t_s: t,
                        rect,
                        class: SynthClass::Person,
                        track_truth: id as u32,
                        colour: lit(colours[id], light[cam]),
                    });
                }
            }
        }
    }
    out
}

/// One clothing colour per walker, no two alike: each channel is one of eight well-spaced levels.
fn clothing(rng: &mut Rng, walkers: usize) -> Vec<[u8; 3]> {
    let mut out: Vec<[u8; 3]> = Vec::with_capacity(walkers);
    while out.len() < walkers {
        let mut level = || (16 + 32 * rng.below(8)) as u8;
        let c = [level(), level(), level()];
        if !out.contains(&c) || out.len() >= 512 {
            out.push(c);
        }
    }
    out
}

/// `colour` under a camera's light `shift`, kept inside `0..=255`.
fn lit(colour: [u8; 3], shift: [i16; 3]) -> [u8; 3] {
    let mut out = colour;
    for (c, s) in out.iter_mut().zip(shift) {
        *c = (i16::from(*c) + s).clamp(0, 255) as u8;
    }
    out
}

/// Noisy pixel box `[x, y, w, h]` of a standing person at `local` on the camera's ground frame,
/// clipped to the image; `None` when it is degenerate.
fn person_box(
    cam: &crate::camera::PinholeCamera,
    local: [f32; 2],
    rng: &mut Rng,
) -> Option<[f32; 4]> {
    let foot = cam.ground_to_image(local)?;
    let head = raised_pixel(cam, local, PERSON_HEIGHT_M)?;
    let height = foot[1] - head[1];
    if height <= 1.0 {
        return None;
    }
    let width = ASPECT * height;
    let mut jitter = |size: f32| size * rng.range(-BOX_NOISE, BOX_NOISE);
    let left = (foot[0] + head[0]) / 2.0 - width / 2.0 + jitter(width);
    let top = head[1] + jitter(height);
    let (w, h) = (width * (1.0 + jitter(1.0)), height * (1.0 + jitter(1.0)));
    let (img_w, img_h) = image_size(cam);
    let (x0, y0) = (left.clamp(0.0, img_w), top.clamp(0.0, img_h));
    let (x1, y1) = ((left + w).clamp(0.0, img_w), (top + h).clamp(0.0, img_h));
    ((x1 - x0) > 1.0 && (y1 - y0) > 1.0).then_some([x0, y0, x1 - x0, y1 - y0])
}
