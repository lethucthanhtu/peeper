//! Camera heights: the pose's height fused with the person-box calibration, and the passive
//! height of each person a camera saw.

use super::{CameraCue, CameraFinding, ViewCue};
use crate::calib::height_from_people;
use crate::camera::PinholeCamera;
use crate::estimate::{Estimate, Method, Source};

/// Person-to-camera height ratios outside this range are impossible for a person on the ground
/// (the same bounds the person-box calibration uses).
const MIN_RATIO: f32 = 0.02;
const MAX_RATIO: f32 = 0.98;

/// One finding per camera cue, in input order.
pub(super) fn resolve(cues: &[CameraCue]) -> Vec<CameraFinding> {
    cues.iter().map(resolve_one).collect()
}

/// The resolved height of camera `id`, when known.
pub(super) fn height_of(cameras: &[CameraFinding], id: u32) -> Option<Estimate<f32>> {
    cameras.iter().find(|c| c.id == id).and_then(|c| c.height)
}

fn resolve_one(cue: &CameraCue) -> CameraFinding {
    let pairs: Vec<([f32; 2], [f32; 2])> = cue.people.iter().map(|p| (p[0], p[1])).collect();
    let from_people = cue
        .view
        .and_then(|v| pinhole(&v, 1.0))
        .and_then(|cam| height_from_people(&cam, &pairs));
    let height = match (cue.height, from_people) {
        (Some(pose), Some(people)) => Some(fuse(pose, people)),
        (pose, people) => pose.or(people),
    };
    let person_heights = match (cue.view, height) {
        (Some(view), Some(h)) => cue
            .people
            .iter()
            .filter_map(|p| person_height(&view, &h, p[0], p[1]))
            .collect(),
        _ => Vec::new(),
    };
    CameraFinding {
        id: cue.id,
        height,
        person_heights,
    }
}

/// Height of a standing person from their foot and head pixels and the camera's height.
///
/// The pixels fix the ratio of the person's height to the camera's; the camera height's
/// uncertainty carries over in proportion. `None` for an invalid view or a box that cannot be a
/// person standing on the ground.
pub fn person_height(
    view: &ViewCue,
    camera_height: &Estimate<f32>,
    foot: [f32; 2],
    head: [f32; 2],
) -> Option<Estimate<f32>> {
    let unit = pinhole(view, 1.0)?;
    let g_foot = unit.image_to_ground(foot)?;
    let g_head = unit.image_to_ground(head)?;
    let r_head = g_head[0].hypot(g_head[1]);
    if r_head <= f32::EPSILON {
        return None;
    }
    let k = 1.0 - g_foot[0].hypot(g_foot[1]) / r_head;
    if !(MIN_RATIO..=MAX_RATIO).contains(&k) {
        return None;
    }
    Some(Estimate {
        value: k * camera_height.value,
        cov: k * k * camera_height.cov,
        source: Source::Auto(Method::PersonHeight),
    })
}

fn pinhole(view: &ViewCue, height_m: f32) -> Option<PinholeCamera> {
    PinholeCamera::new(
        view.f_px,
        [view.cx, view.cy],
        [0.0, 0.0],
        height_m,
        view.tilt_rad,
        view.roll_rad,
    )
    .ok()
}

/// Inverse-variance fusion; an exact value (zero variance) wins outright. The source is the
/// tighter input's.
fn fuse(a: Estimate<f32>, b: Estimate<f32>) -> Estimate<f32> {
    if a.cov.is_nan() || a.cov <= 0.0 {
        return a;
    }
    if b.cov.is_nan() || b.cov <= 0.0 {
        return b;
    }
    let (wa, wb) = (1.0 / a.cov, 1.0 / b.cov);
    Estimate {
        value: (a.value * wa + b.value * wb) / (wa + wb),
        cov: 1.0 / (wa + wb),
        source: if a.cov <= b.cov { a.source } else { b.source },
    }
}
