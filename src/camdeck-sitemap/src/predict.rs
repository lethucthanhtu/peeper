//! Where a tracked person will be on the ground in the next two seconds (ADR-0078 section 6):
//! constant velocity on the ground, not in the picture, because perspective makes a steady walk
//! speed up in pixels as it comes closer.
//!
//! Everything is in the camera frame (+y along the heading, +x to its right, metres). Placing
//! the path on the map also needs the position and yaw of the pose; whoever does that has to
//! check their confidence, which this module does not read.

use camdeck_geo::PinholeCamera;
use camdeck_geo::estimate::ConfidenceLabel;

use crate::pose::{CameraPose, PoseState};
use crate::tracker::Motion;

/// How far ahead the points of a [`GroundPath`] are, seconds.
pub const STEPS_S: [f32; 4] = [0.5, 1.0, 1.5, 2.0];

/// One ground point per entry of [`STEPS_S`], metres in the camera frame.
pub type GroundPath = [[f32; 2]; STEPS_S.len()];

/// The ground path of a track seen by a camera with `pose`, whose picture is `image_px` (width,
/// height) pixels. `None` when the pose is not known or the height, tilt or field of view it
/// projects with is [`ConfidenceLabel::Low`], and whenever [`ground_path`] gives none.
pub fn predicted_path(pose: &PoseState, image_px: [f32; 2], motion: &Motion) -> Option<GroundPath> {
    ground_path(&camera(pose.pose()?, image_px)?, image_px, motion)
}

/// The ground path of a track seen by `camera`. `None` when the track was at or above the
/// horizon at either end of its measured motion, or when a point is not finite.
pub fn ground_path(
    camera: &PinholeCamera,
    image_px: [f32; 2],
    motion: &Motion,
) -> Option<GroundPath> {
    let ground = |p: [f32; 2]| camera.image_to_ground([p[0] * image_px[0], p[1] * image_px[1]]);
    let back = |axis: usize| motion.foot[axis] - motion.velocity[axis] * motion.over_s;
    let from = ground([back(0), back(1)])?;
    let to = ground(motion.foot)?;
    let path = STEPS_S.map(|s| {
        let ahead = s / motion.over_s;
        [0, 1].map(|axis| to[axis] + (to[axis] - from[axis]) * ahead)
    });
    path.iter().flatten().all(|v| v.is_finite()).then_some(path)
}

/// The camera model of `pose`; `None` when it is not trusted or not usable.
fn camera(pose: &CameraPose, image_px: [f32; 2]) -> Option<PinholeCamera> {
    let low = [pose.height_m, pose.tilt_deg, pose.hfov_deg]
        .iter()
        .any(|e| e.label() == ConfidenceLabel::Low);
    if low {
        return None;
    }
    let [w, h] = image_px;
    let half = (pose.hfov_deg.value.to_radians() / 2.0).tan();
    PinholeCamera::new(
        w / 2.0 / half,
        [w / 2.0, h / 2.0],
        pose.distortion,
        pose.height_m.value,
        pose.tilt_deg.value.to_radians(),
        0.0,
    )
    .ok()
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use camdeck_geo::estimate::{Estimate, Source};

    use super::*;
    use crate::key::View;

    const IMAGE_PX: [f32; 2] = [1000.0, 1000.0];

    fn estimate(value: f32, relative_sigma: f32) -> Estimate<f32> {
        Estimate {
            value,
            cov: (value * relative_sigma).powi(2),
            source: Source::OwnerSet,
        }
    }

    /// 3 m up, looking 45 degrees down with a 90 degree lens: the focal length is 500 px, the
    /// horizon is the top row, the picture centre is 3 m ahead.
    fn pose() -> CameraPose {
        CameraPose {
            xy: Estimate {
                value: [0.0, 0.0],
                cov: [[0.0; 2]; 2],
                source: Source::OwnerSet,
            },
            height_m: estimate(3.0, 0.05),
            yaw_deg: estimate(90.0, 0.05),
            tilt_deg: estimate(45.0, 0.05),
            hfov_deg: estimate(90.0, 0.05),
            distortion: [0.0, 0.0],
        }
    }

    fn known(pose: CameraPose) -> PoseState {
        PoseState::Known {
            view: View::Home,
            pose,
        }
    }

    /// A track that moved from `was` to `foot` (normalised) in `over_s` seconds.
    fn moved(was: [f32; 2], foot: [f32; 2], over_s: f32) -> Motion {
        Motion {
            foot,
            velocity: [(foot[0] - was[0]) / over_s, (foot[1] - was[1]) / over_s],
            over_s,
        }
    }

    /// (0, 9) m to (2.1213, 3) m in 4 s; see `the_path_matches_a_hand_computed_walk`.
    fn walk() -> Motion {
        moved([0.5, 0.25], [0.75, 0.5], 4.0)
    }

    fn assert_near(got: [f32; 2], want: [f32; 2]) {
        let off = (got[0] - want[0]).hypot(got[1] - want[1]);
        assert!(off < 0.01, "got {got:?}, want {want:?}");
    }

    /// Pixel (500, 250) looks atan(250 / 500) above the 45 degree axis, so 18.435 degrees down:
    /// 3 / tan(18.435) = 9 m ahead. Pixel (750, 500) is 3 m ahead and 3 * sqrt(2) * 250 / 500 =
    /// 2.1213 m right. Over 4 s that is (0.5303, -1.5) m/s.
    #[test]
    fn the_path_matches_a_hand_computed_walk() {
        let path = predicted_path(&known(pose()), IMAGE_PX, &walk()).expect("a path");
        assert_near(path[0], [2.3865, 2.25]);
        assert_near(path[1], [2.6517, 1.5]);
        assert_near(path[2], [2.9168, 0.75]);
        assert_near(path[3], [3.1820, 0.0]);
    }

    #[test]
    fn a_standing_person_stays_at_the_foot_point() {
        let still = moved([0.75, 0.5], [0.75, 0.5], 1.0);
        let path = predicted_path(&known(pose()), IMAGE_PX, &still).expect("a path");
        for point in path {
            assert_near(point, [2.1213, 3.0]);
        }
    }

    #[test]
    fn a_foot_at_or_above_the_horizon_has_no_path() {
        for y in [0.0, -0.1] {
            let up = moved([0.5, 0.5], [0.5, y], 1.0);
            assert_eq!(predicted_path(&known(pose()), IMAGE_PX, &up), None);
            let down = moved([0.5, y], [0.5, 0.5], 1.0);
            assert_eq!(predicted_path(&known(pose()), IMAGE_PX, &down), None);
        }
    }

    #[test]
    fn a_low_height_tilt_or_lens_has_no_path() {
        let blur: [fn(&mut CameraPose); 3] = [
            |p| p.height_m = estimate(3.0, 0.31),
            |p| p.tilt_deg = estimate(45.0, 0.31),
            |p| p.hfov_deg = estimate(90.0, 0.31),
        ];
        for (i, blur) in blur.into_iter().enumerate() {
            let mut low = pose();
            blur(&mut low);
            assert_eq!(
                predicted_path(&known(low), IMAGE_PX, &walk()),
                None,
                "field {i}"
            );
        }
        let mut fair = pose();
        fair.height_m = estimate(3.0, 0.2);
        assert!(predicted_path(&known(fair), IMAGE_PX, &walk()).is_some());
    }

    #[test]
    fn a_camera_whose_pose_is_not_known_has_no_path() {
        let since = Instant::now();
        let moving = PoseState::Settling {
            since,
            expect: Some(View::Home),
        };
        for state in [PoseState::Unknown { since }, moving] {
            assert_eq!(predicted_path(&state, IMAGE_PX, &walk()), None);
        }
    }

    #[test]
    fn numbers_that_are_not_finite_have_no_path() {
        let mut frozen = walk();
        frozen.over_s = 0.0;
        let mut wild = walk();
        wild.velocity = [f32::INFINITY, 0.0];
        for motion in [frozen, wild] {
            assert_eq!(predicted_path(&known(pose()), IMAGE_PX, &motion), None);
        }
        assert_eq!(predicted_path(&known(pose()), [0.0, 0.0], &walk()), None);
    }
}
