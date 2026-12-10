use super::*;

fn geo() -> FrameGeometry {
    FrameGeometry::from_hfov(640, 360, 90.0)
}

#[test]
fn hfov_round_trips_and_vfov_follows_aspect() {
    assert!((geo().hfov_deg() - 90.0).abs() < 1e-9);
    assert!((geo().vfov_deg() - 58.7).abs() < 0.2);
}

#[test]
fn pose_rotation_round_trips() {
    for &(y, p, r) in &[
        (0.0, 0.0, 0.0),
        (120.0, 20.0, 3.0),
        (-170.0, -40.0, -8.0),
        (45.0, 70.0, 12.0),
    ] {
        let back = Pose::from_rotation(
            &Pose {
                yaw: y,
                pitch: p,
                roll: r,
            }
            .rotation(),
        );
        assert!(
            (back.yaw - y).abs() < 1e-9
                && (back.pitch - p).abs() < 1e-9
                && (back.roll - r).abs() < 1e-9
        );
    }
}

#[test]
fn frame_centre_looks_at_the_pose_and_pan_right_moves_yaw_up() {
    let (yaw, pitch) = frame_to_angles(&geo(), &Pose::new(30.0, 10.0), 0.5, 0.5);
    assert!((yaw - 30.0).abs() < 1e-9 && (pitch - 10.0).abs() < 1e-9);
    let (right, _) = frame_to_angles(&geo(), &Pose::new(0.0, 0.0), 1.0, 0.5);
    assert!(
        (right - 45.0).abs() < 1e-9,
        "the right edge of a 90 degree view is at 45 degrees"
    );
    let (_, up) = frame_to_angles(&geo(), &Pose::new(0.0, 0.0), 0.5, 0.0);
    assert!(up > 25.0, "the top edge looks up");
}

#[test]
fn angles_to_frame_inverts_frame_to_angles() {
    let pose = Pose {
        yaw: -75.0,
        pitch: 15.0,
        roll: 4.0,
    };
    for &(x, y) in &[(0.1, 0.2), (0.5, 0.5), (0.9, 0.8)] {
        let (yaw, pitch) = frame_to_angles(&geo(), &pose, x, y);
        let (bx, by) = angles_to_frame(&geo(), &pose, yaw, pitch).expect("in front");
        assert!((bx - x).abs() < 1e-9 && (by - y).abs() < 1e-9);
    }
    assert!(angles_to_frame(&geo(), &Pose::new(0.0, 0.0), 180.0, 0.0).is_none());
}
