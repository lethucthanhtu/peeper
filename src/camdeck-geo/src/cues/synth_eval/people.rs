//! Per-camera cues: position, view and the standing people a calibration reads.

use super::geom::{V2, to_world};
use super::rng::Rng;
use super::scene::Scene;
use crate::PinholeCamera;
use crate::cues::{CameraCue, ViewCue};

/// Camera position noise, metres (one standard deviation).
pub(super) const XY_SIGMA_M: f32 = 0.15;
/// Pixel noise on every foot and head point.
const PIXEL_SIGMA_PX: f32 = 1.0;
/// Number of people per camera, inclusive range.
const PEOPLE: (usize, usize) = (6, 10);
/// Person height range, metres.
const PERSON_M: (f32, f32) = (1.6, 1.85);
/// Distance range of the people from the camera, metres.
const DISTANCE_M: (f32, f32) = (4.0, 20.0);
/// Attempts per person before the camera gets fewer people.
const ATTEMPTS: usize = 2000;

/// The image size of the truth lens: twice the principal point.
pub(super) fn image_size(lens: &PinholeCamera) -> [f32; 2] {
    [lens.cx * 2.0, lens.cy * 2.0]
}

/// Whether a pixel lies inside the picture.
fn in_image(lens: &PinholeCamera, px: [f32; 2]) -> bool {
    let [w, h] = image_size(lens);
    (0.0..w).contains(&px[0]) && (0.0..h).contains(&px[1])
}

/// The pixel of a point at height `z` above the ground over the camera-frame ground point
/// `local`: the lens is lowered by `z` so the ground projection reads the raised point.
pub(super) fn project_at(lens: &PinholeCamera, local: V2, z: f32) -> Option<[f32; 2]> {
    let lowered = PinholeCamera {
        height_m: lens.height_m - z,
        ..*lens
    };
    lowered.ground_to_image(local)
}

/// The cue of camera `i`: noisy position, the truth lens as a view and people to calibrate on.
pub(super) fn camera_cue(scene: &Scene, i: usize, rng: &mut Rng) -> CameraCue {
    let truth = &scene.y.cameras[i];
    let (lens, pos, yaw) = truth.camera;
    CameraCue {
        id: i as u32,
        xy: rng.jitter(pos, XY_SIGMA_M),
        xy_sigma_m: XY_SIGMA_M,
        height: None,
        view: Some(ViewCue {
            f_px: lens.f_px,
            cx: lens.cx,
            cy: lens.cy,
            tilt_rad: lens.tilt_rad,
            roll_rad: lens.roll_rad,
        }),
        people: people(scene, i, &lens, pos, yaw, rng),
    }
}

/// Foot and head pixels of 6 to 10 people standing in view.
fn people(
    scene: &Scene,
    i: usize,
    lens: &PinholeCamera,
    pos: V2,
    yaw: f32,
    rng: &mut Rng,
) -> Vec<[V2; 2]> {
    let want = PEOPLE.0 + rng.below(PEOPLE.1 - PEOPLE.0 + 1);
    let half_fov = (lens.cx / lens.f_px).atan() * 0.9;
    let mut out = Vec::with_capacity(want);
    let mut attempts = 0;
    while out.len() < want && attempts < ATTEMPTS {
        attempts += 1;
        let d = rng.range(DISTANCE_M.0, DISTANCE_M.1);
        let a = rng.range(-half_fov, half_fov);
        let local = [d * a.sin(), d * a.cos()];
        let height = rng.range(PERSON_M.0, PERSON_M.1);
        let world = to_world(pos, yaw, local);
        if !scene.clear(i, world, height, None) {
            continue;
        }
        let (Some(foot), Some(head)) = (
            project_at(lens, local, 0.0),
            project_at(lens, local, height),
        ) else {
            continue;
        };
        if in_image(lens, foot) && in_image(lens, head) {
            out.push([foot, head].map(|p| {
                [
                    p[0] + rng.normal(PIXEL_SIGMA_PX),
                    p[1] + rng.normal(PIXEL_SIGMA_PX),
                ]
            }));
        }
    }
    out
}
