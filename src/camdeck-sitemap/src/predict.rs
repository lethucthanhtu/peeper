//! Where a tracked person will be on the ground in the next two seconds (ADR-0078 section 6):
//! constant velocity on the ground, not in the picture, because perspective makes a steady walk
//! speed up in pixels as it comes closer.
//!
//! Everything is in the camera frame (+y along the heading, +x to its right, metres). Projection
//! requires a trusted pose and calibration that `PinholeCamera::new` accepts. Placing the path on
//! the map also needs the position and yaw of the pose.

use camdeck_geo::PinholeCamera;
use camdeck_geo::estimate::ConfidenceLabel;

use crate::pose::{CameraPose, PoseState};
use crate::tracker::TrackMotion;

/// How far ahead the points of a [`GroundPath`] are, seconds.
pub const STEPS_S: [f32; 4] = [0.5, 1.0, 1.5, 2.0];

/// The shortest observed motion a speed is read from, seconds. Over less than one frame of a slow
/// (5 per second) detector the jitter of the box, a few pixels, is as large as the step itself.
/// A shorter span gives no prediction: a two-frame track from a detector above 5 per second waits
/// for more frames.
const MIN_OVER_S: f32 = 0.2;

/// The fastest ground motion that is a person, m/s: about the peak of a sprint.
const MAX_SPEED_MPS: f32 = 12.0;

/// The farthest a foot point can be from the camera, metres. The site map draws a camera's reach
/// to 30 m at most, and a person is still detected somewhat beyond that. At 50 m a 1.7 m person
/// seen through a 90 degree lens is 7 px tall in the 416 px wide input of the detector, less than
/// one of its finest cells (8 px). A foot that projects farther is so near the horizon that one
/// pixel is many metres, and its path means nothing.
const MAX_RANGE_M: f32 = 50.0;
/// An angle is trusted when its absolute standard deviation is no wider than this many degrees.
pub const ANGLE_SIGMA_LIMIT_DEG: f32 = 15.0;

/// One ground point per entry of [`STEPS_S`], metres in the camera frame.
pub type GroundPath = [[f32; 2]; STEPS_S.len()];

/// The ground path of a track seen by a camera with `pose`, whose picture is `image_px` (width,
/// height) pixels. `None` when the pose is not known or the height, tilt or field of view it
/// projects with is [`ConfidenceLabel::Low`], and whenever [`ground_path`] gives none.
pub fn predicted_path(
    pose: &PoseState,
    image_px: [f32; 2],
    motion: &TrackMotion,
) -> Option<GroundPath> {
    ground_path(&camera(pose.pose()?, image_px)?, image_px, motion)
}

/// Project one normalised picture point to the ground in camera-frame metres.
///
/// `None` when the pose is not known, its height, tilt or field of view is Low, the picture has
/// no positive finite size, the point is not finite, it is at or above the horizon, or it is more
/// than [`MAX_RANGE_M`] from the camera.
pub fn ground_point(pose: &PoseState, image_px: [f32; 2], point: [f32; 2]) -> Option<[f32; 2]> {
    project_ground(&camera(pose.pose()?, image_px)?, image_px, point)
}

/// Build the pinhole camera once for consumers that project more than one point from one frame.
pub fn camera_for_prediction(pose: &PoseState, image_px: [f32; 2]) -> Option<PinholeCamera> {
    camera(pose.pose()?, image_px)
}

/// The ground path of a track seen by `camera`. `None` when the picture has no positive, finite
/// size, the motion was measured over less than [`MIN_OVER_S`] or was faster than
/// [`MAX_SPEED_MPS`], either end of it is at or above the horizon or farther than
/// [`MAX_RANGE_M`], or a point is not finite.
///
/// Only the measured ends are checked against the range. The path itself may leave the picture:
/// someone walking towards the camera passes under it and on behind it.
pub fn ground_path(
    camera: &PinholeCamera,
    image_px: [f32; 2],
    motion: &TrackMotion,
) -> Option<GroundPath> {
    let usable = picture_size(image_px) && motion.over_s >= MIN_OVER_S && motion.over_s.is_finite();
    if !usable {
        return None;
    }
    let back = |axis: usize| motion.foot[axis] - motion.velocity[axis] * motion.over_s;
    let from = project_ground(camera, image_px, [back(0), back(1)])?;
    let to = project_ground(camera, image_px, motion.foot)?;
    let speed = (to[0] - from[0]).hypot(to[1] - from[1]) / motion.over_s;
    if speed > MAX_SPEED_MPS {
        return None;
    }
    let path = STEPS_S.map(|s| {
        let ahead = s / motion.over_s;
        [0, 1].map(|axis| to[axis] + (to[axis] - from[axis]) * ahead)
    });
    path.iter().flatten().all(|v| v.is_finite()).then_some(path)
}

fn picture_size(image_px: [f32; 2]) -> bool {
    image_px.iter().all(|&side| side > 0.0 && side.is_finite())
}

/// The single pixel-to-ground projection used by paths and their start point.
fn project_ground(camera: &PinholeCamera, image_px: [f32; 2], point: [f32; 2]) -> Option<[f32; 2]> {
    if !picture_size(image_px) || !point.iter().all(|v| v.is_finite()) {
        return None;
    }
    let ground = camera.image_to_ground([point[0] * image_px[0], point[1] * image_px[1]])?;
    (ground.iter().all(|v| v.is_finite()) && ground[0].hypot(ground[1]) <= MAX_RANGE_M)
        .then_some(ground)
}

/// The camera model of `pose`; `None` when it is not trusted or not usable.
fn camera(pose: &CameraPose, image_px: [f32; 2]) -> Option<PinholeCamera> {
    if !trusted_projection_pose(pose) {
        return None;
    }
    if !picture_size(image_px) {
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

/// Whether projection inputs are finite, physically usable, and sufficiently trusted.
pub fn trusted_projection_pose(pose: &CameraPose) -> bool {
    let hfov_f_px = 0.5 / (pose.hfov_deg.value.to_radians() / 2.0).tan();
    pose.height_m.label() != ConfidenceLabel::Low
        && pose.height_m.value.is_finite()
        && pose.height_m.value > 0.0
        && pose.height_m.cov.is_finite()
        && pose.height_m.cov >= 0.0
        && trusted_angle(pose.tilt_deg)
        && trusted_angle(pose.hfov_deg)
        && pose.hfov_deg.value.is_finite()
        && pose.hfov_deg.value > 0.0
        && pose.hfov_deg.value < 180.0
        && pose.tilt_deg.value.to_radians().abs() < camdeck_geo::camera::MAX_TILT_RAD
        && PinholeCamera::new(
            hfov_f_px,
            [0.0, 0.0],
            pose.distortion,
            pose.height_m.value,
            pose.tilt_deg.value.to_radians(),
            0.0,
        )
        .is_ok()
}

/// Angle confidence must use an absolute sigma: relative error makes zero degrees look unknown.
pub fn trusted_angle(angle: camdeck_geo::Estimate<f32>) -> bool {
    angle.value.is_finite()
        && angle.cov.is_finite()
        && angle.cov >= 0.0
        && angle.cov.sqrt() <= ANGLE_SIGMA_LIMIT_DEG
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
            reach_set_m: None,
        }
    }

    fn known(pose: CameraPose) -> PoseState {
        PoseState::Known {
            view: View::Home,
            pose,
        }
    }

    /// A track that moved from `was` to `foot` (normalised) in `over_s` seconds.
    fn moved(was: [f32; 2], foot: [f32; 2], over_s: f32) -> TrackMotion {
        TrackMotion {
            foot,
            velocity: [(foot[0] - was[0]) / over_s, (foot[1] - was[1]) / over_s],
            over_s,
        }
    }

    /// (0, 9) m to (2.1213, 3) m in 4 s; see `the_path_matches_a_hand_computed_walk`.
    fn walk() -> TrackMotion {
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

    /// The same walk in a 2000 x 1000 picture: the focal length is 1000 px and the centre is
    /// (1000, 500). Pixel (1000, 250) looks atan(250 / 1000) above the axis: 5 m ahead. Pixel
    /// (1500, 500) is 3 m ahead and 2.1213 m right. Over 4 s that is (0.5303, -0.5) m/s.
    #[test]
    fn a_wide_picture_keeps_its_width_and_height_apart() {
        let path = predicted_path(&known(pose()), [2000.0, 1000.0], &walk()).expect("a path");
        assert_near(path[0], [2.3865, 2.75]);
        assert_near(path[1], [2.6517, 2.5]);
        assert_near(path[2], [2.9168, 2.25]);
        assert_near(path[3], [3.1820, 2.0]);
    }

    #[test]
    fn a_span_too_short_to_measure_a_speed_has_no_path() {
        // 4 mm in 1 ms: 4.2 m/s, a speed a person can have.
        let blink = moved([0.4995, 0.5], [0.5, 0.5], 0.001);
        assert_eq!(predicted_path(&known(pose()), IMAGE_PX, &blink), None);
        for over_s in [-4.0, f32::NAN, f32::INFINITY] {
            let motion = TrackMotion { over_s, ..walk() };
            assert_eq!(predicted_path(&known(pose()), IMAGE_PX, &motion), None);
        }
    }

    /// A foot on the middle column at row `r` of 1000 is `3000 / r - 3` m ahead of the camera.
    /// Row 20 is 147 m, row 10 is 297 m: 150 m/s for a step of ten pixels.
    #[test]
    fn a_foot_near_the_horizon_has_no_path() {
        for (was, foot) in [(0.02, 0.01), (0.01, 0.02)] {
            let far = moved([0.5, was], [0.5, foot], 1.0);
            assert_eq!(predicted_path(&known(pose()), IMAGE_PX, &far), None);
        }
    }

    /// Row 100 is 27 m ahead and row 200 is 12 m: 15 m/s, both ends well in range.
    #[test]
    fn a_motion_faster_than_a_sprint_has_no_path() {
        for (was, foot) in [(0.1, 0.2), (0.2, 0.1)] {
            let fast = moved([0.5, was], [0.5, foot], 1.0);
            assert_eq!(predicted_path(&known(pose()), IMAGE_PX, &fast), None);
        }
    }

    /// Row 65 is 43.15 m ahead. On the right edge it is also 32.63 m to the side: 54.1 m away.
    #[test]
    fn a_standing_foot_out_of_range_has_no_path() {
        for foot in [[0.5, 0.000_001], [0.5, 0.056], [1.0, 0.065]] {
            let still = moved(foot, foot, 1.0);
            assert_eq!(
                predicted_path(&known(pose()), IMAGE_PX, &still),
                None,
                "{foot:?}"
            );
        }
    }

    /// Row 57 is 49.63 m ahead, row 56 is 50.57 m: 0.94 m/s across the limit.
    #[test]
    fn a_motion_with_one_end_out_of_range_has_no_path() {
        for (was, foot) in [(0.057, 0.056), (0.056, 0.057)] {
            let across = moved([0.5, was], [0.5, foot], 1.0);
            assert_eq!(
                predicted_path(&known(pose()), IMAGE_PX, &across),
                None,
                "{was} to {foot}"
            );
        }
    }

    #[test]
    fn a_standing_foot_just_in_range_has_a_path() {
        let still = moved([0.5, 0.057], [0.5, 0.057], 1.0);
        let path = predicted_path(&known(pose()), IMAGE_PX, &still).expect("a path");
        assert_near(path[3], [0.0, 49.6316]);
    }

    /// Two frames of a detector at 4 per second, 1.7 m/s to the right.
    #[test]
    fn a_walker_seen_in_two_frames_has_a_path() {
        let step = moved([0.45, 0.5], [0.5, 0.5], 0.25);
        let path = predicted_path(&known(pose()), IMAGE_PX, &step).expect("a path");
        assert_near(path[3], [3.3941, 3.0]);
    }

    #[test]
    fn a_picture_without_a_positive_finite_size_has_no_path() {
        let camera = camera(&pose(), IMAGE_PX).expect("a camera");
        for px in [
            [0.0, 1000.0],
            [1000.0, 0.0],
            [-1000.0, 1000.0],
            [f32::NAN, 1000.0],
            [f32::INFINITY, 1000.0],
            [1000.0, f32::INFINITY],
        ] {
            assert_eq!(ground_path(&camera, px, &walk()), None, "{px:?}");
        }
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
    fn a_ground_point_uses_the_same_projection_as_the_path() {
        let state = known(pose());
        let foot = ground_point(&state, IMAGE_PX, [0.75, 0.5]).expect("a ground point");
        assert_near(foot, [2.1213, 3.0]);
        let path = predicted_path(&state, IMAGE_PX, &walk()).expect("a path");
        assert_near(path[0], [2.3865, 2.25]);
        assert!(
            (path[0][0] - foot[0]).hypot(path[0][1] - foot[1]) > 0.5,
            "the path start is half a second ahead of the current point"
        );
        assert_eq!(ground_point(&state, IMAGE_PX, [0.5, 0.0]), None);
        assert_eq!(ground_point(&state, IMAGE_PX, [0.5, 0.01]), None);
        assert_eq!(ground_point(&state, IMAGE_PX, [1.5, 0.057]), None);
        assert_eq!(ground_point(&state, [0.0, 1000.0], [0.75, 0.5]), None);
        assert_eq!(ground_point(&state, [f32::NAN, 1000.0], [0.75, 0.5]), None);
        assert_eq!(ground_point(&state, IMAGE_PX, [f32::NAN, 0.5]), None);
        assert_eq!(ground_point(&state, IMAGE_PX, [0.0, 0.0]), None);
    }

    #[test]
    fn a_ground_point_requires_a_trusted_camera_pose() {
        let since = Instant::now();
        assert_eq!(
            ground_point(&PoseState::Unknown { since }, IMAGE_PX, [0.75, 0.5]),
            None
        );
        let mut low = pose();
        low.tilt_deg = estimate(45.0, 0.35);
        assert_eq!(ground_point(&known(low), IMAGE_PX, [0.75, 0.5]), None);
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
            |p| p.tilt_deg = estimate(45.0, 0.35),
            |p| p.hfov_deg = estimate(90.0, 0.25),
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
