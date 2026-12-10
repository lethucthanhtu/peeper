use super::*;

fn pose(yaw: f64, pitch: f64, roll: f64) -> Mat3 {
    Pose { yaw, pitch, roll }.rotation()
}

/// Tilts the whole world about its x axis by `deg`, as an unlevelled solution would be.
fn tilt_world(rots: &[Mat3], deg: f64) -> Vec<Mat3> {
    let (s, c) = deg.to_radians().sin_cos();
    let t = [[1.0, 0.0, 0.0], [0.0, c, -s], [0.0, s, c]];
    rots.iter().map(|r| mat3::mul(&t, r)).collect()
}

#[test]
fn a_tilted_sweep_is_levelled_and_starts_at_yaw_zero() {
    let truth: Vec<Mat3> = [-60.0, -30.0, 0.0, 30.0, 60.0]
        .iter()
        .map(|&y| pose(y, 0.0, 0.0))
        .collect();
    let mut rots = tilt_world(&truth, 12.0);
    level(&mut rots);
    for (k, r) in rots.iter().enumerate() {
        let p = Pose::from_rotation(r);
        assert!(
            p.pitch.abs() < 1e-6 && p.roll.abs() < 1e-6,
            "frame {k}: {p:?}"
        );
        let expect = -60.0 + 30.0 * k as f64 - (-60.0);
        assert!(
            (p.yaw - expect).abs() < 1e-6,
            "frame {k}: yaw {} vs {expect}",
            p.yaw
        );
    }
}

#[test]
fn frames_that_all_look_the_same_way_are_only_given_the_yaw_reference() {
    let mut rots = vec![pose(40.0, 5.0, 0.0), pose(40.0, 5.0, 0.0)];
    level(&mut rots);
    assert!(Pose::from_rotation(&rots[0]).yaw.abs() < 1e-9);
}

#[test]
fn eigen_solver_orders_values() {
    let (values, vectors) = eigen_symmetric([[3.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 2.0]]);
    assert_eq!(values, [1.0, 2.0, 3.0]);
    assert!(vectors[0][1].abs() > 0.999);
}
