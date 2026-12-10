use super::*;

fn pano() -> Equirect {
    Equirect {
        width: 3600,
        height: 600,
        yaw_min_deg: -170.0,
        yaw_max_deg: 190.0,
        pitch_min_deg: -30.0,
        pitch_max_deg: 30.0,
    }
}

#[test]
fn pixel_angle_round_trip() {
    for &(px, py) in &[(0.0, 0.0), (1800.0, 300.0), (3599.5, 599.5), (123.25, 77.5)] {
        let (yaw, pitch) = equirect_to_angles(&pano(), px, py);
        let (bx, by) = angles_to_equirect(&pano(), yaw, pitch).expect("covered");
        assert!(
            (bx - px).abs() < 1e-6 && (by - py).abs() < 1e-6,
            "{px},{py} -> {bx},{by}"
        );
    }
}

#[test]
fn centre_pixel_is_the_range_midpoint_and_up_is_positive_pitch() {
    let (yaw, pitch) = equirect_to_angles(&pano(), 1800.0, 300.0);
    assert!((yaw - 10.0).abs() < 1e-9 && pitch.abs() < 1e-9);
    let (_, top) = equirect_to_angles(&pano(), 0.0, 0.0);
    assert!((top - 30.0).abs() < 1e-9);
}

#[test]
fn wrapping_yaw_is_found_and_outside_is_rejected() {
    // The panorama spans 170..190 past +180, which is -190..-170 as an angle.
    let (px, _) = angles_to_equirect(&pano(), -175.0, 0.0).expect("wrapped");
    assert!((px - 3550.0).abs() < 1e-6);
    assert!(angles_to_equirect(&pano(), 0.0, 45.0).is_none());
    let narrow = Equirect {
        yaw_max_deg: -100.0,
        ..pano()
    };
    assert!(angles_to_equirect(&narrow, 40.0, 0.0).is_none());
}
