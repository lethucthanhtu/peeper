//! The indoor frame: warm walls with mild texture, a ceiling, a wood floor and framed pictures.
//! Nothing in it is blue, so no pixel can pass for sky.

use image::{Rgb, RgbImage};

use super::FRAME_SIZE;

/// Horizontal field of view of the fixture camera, in degrees.
const HFOV_DEG: f64 = 70.0;
/// Framed pictures hung on the walls around the room.
const PICTURES: usize = 8;

/// Renders the room at gain 1 and without sensor noise.
pub(super) fn indoor(seed: u64, yaw_deg: f64) -> RgbImage {
    let (w, h) = FRAME_SIZE;
    let focal = f64::from(w) / 2.0 / (HFOV_DEG.to_radians() / 2.0).tan();
    let shift = (focal * yaw_deg.to_radians()) as i64;
    let mut rng = fastrand::Rng::with_seed(seed ^ 0x0001_D004);
    let r = 185.0 + rng.f32() * 30.0;
    let wall = [r, r - 14.0 - rng.f32() * 8.0, r - 42.0 - rng.f32() * 10.0];
    let mut frame = RgbImage::from_fn(w, h, |x, y| {
        let xs = i64::from(x) + shift;
        let base = surface(y, h, wall);
        let block = hash(seed, xs.div_euclid(9), i64::from(y / 9)) - 0.5;
        let fine = hash(seed ^ 1, xs, i64::from(y)) - 0.5;
        Rgb(base.map(|v| (v + block * 9.0 + fine * 5.0).clamp(0.0, 255.0) as u8))
    });
    for _ in 0..PICTURES {
        let around = rng.f64() * 360.0 - 180.0;
        let half = 3.0 + rng.f64() * 5.0;
        let top = 0.14 + rng.f32() * 0.2;
        let height = 0.12 + rng.f32() * 0.2;
        let red = 90.0 + rng.f32() * 140.0;
        let color = [
            red,
            red * (0.55 + rng.f32() * 0.35),
            red * (0.3 + rng.f32() * 0.3),
        ];
        let delta = (around - yaw_deg + 540.0).rem_euclid(360.0) - 180.0;
        if delta.abs() + half > 80.0 {
            continue;
        }
        let at = |deg: f64| f64::from(w) / 2.0 + focal * deg.to_radians().tan();
        let (x0, x1) = (at(delta - half) as i64, at(delta + half) as i64);
        let (y0, y1) = ((top * h as f32) as i64, ((top + height) * h as f32) as i64);
        fill(
            &mut frame,
            (x0, y0, x1, y1),
            color,
            [color[0] * 0.5, color[1] * 0.5, color[2] * 0.5],
        );
    }
    frame
}

/// Colour of the room surface on row `y`: ceiling, wall, skirting and floor.
fn surface(y: u32, h: u32, wall: [f32; 3]) -> [f32; 3] {
    let t = y as f32 / h as f32;
    if t < 0.08 {
        wall.map(|v| (v + 25.0).min(250.0))
    } else if t < 0.72 {
        wall.map(|v| v - 12.0 * t)
    } else if t < 0.75 {
        wall.map(|v| v * 0.55)
    } else {
        let plank = if (y / 12).is_multiple_of(2) {
            0.0
        } else {
            14.0
        };
        [128.0 - plank, 92.0 - plank, 60.0 - plank]
    }
}

/// Fills the rectangle `(x0, y0, x1, y1)` with `color` and a 2 px `border`.
fn fill(frame: &mut RgbImage, rect: (i64, i64, i64, i64), color: [f32; 3], border: [f32; 3]) {
    let (x0, y0, x1, y1) = rect;
    for y in y0.max(0)..y1.min(i64::from(frame.height())) {
        for x in x0.max(0)..x1.min(i64::from(frame.width())) {
            let edge = x - x0 < 2 || x1 - x <= 2 || y - y0 < 2 || y1 - y <= 2;
            let c = if edge { border } else { color };
            frame.put_pixel(x as u32, y as u32, Rgb(c.map(|v| v as u8)));
        }
    }
}

/// Hash of a lattice point to `0..1`.
fn hash(salt: u64, x: i64, y: i64) -> f32 {
    let mut h = salt
        ^ (x as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (y as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    h ^= h >> 33;
    h = h.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
    h ^= h >> 33;
    (h >> 40) as f32 / (1u64 << 24) as f32
}
