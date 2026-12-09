use super::*;
use core::f32::consts::{FRAC_PI_2, PI};

fn camera(tilt_deg: f32) -> PinholeCamera {
    PinholeCamera {
        f_px: 1400.0,
        cx: 960.0,
        cy: 540.0,
        k1: -0.2,
        k2: 0.05,
        height_m: 3.0,
        tilt_rad: tilt_deg.to_radians(),
        roll_rad: 0.0,
    }
}

/// 5 x 4 grid of pixels spread over the 1920x1080 frame.
fn frame_points() -> Vec<[f32; 2]> {
    (0..5)
        .flat_map(|i| (0..4).map(move |j| [30.0 + i as f32 * 465.0, 20.0 + j as f32 * 345.0]))
        .collect()
}

fn assert_close(a: [f32; 2], b: [f32; 2], tol: f32) {
    assert!(
        (a[0] - b[0]).abs() < tol && (a[1] - b[1]).abs() < tol,
        "{a:?} vs {b:?}"
    );
}

#[test]
fn image_to_ground_roundtrips() {
    let mut cam = camera(30.0);
    for roll in [0.0, 0.05] {
        cam.roll_rad = roll;
        let points = frame_points();
        assert_eq!(points.len(), 20);
        for p in points {
            let g = cam.image_to_ground(p).expect("below the horizon");
            let back = cam.ground_to_image(g).expect("in front of the camera");
            assert_close(back, p, 1e-2);
        }
    }
}

#[test]
fn image_centre_hits_ground_at_height_over_tan_tilt() {
    let g = camera(30.0)
        .image_to_ground([960.0, 540.0])
        .expect("below the horizon");
    assert_close(g, [0.0, 3.0 / 30f32.to_radians().tan()], 1e-3);
}

#[test]
fn distortion_roundtrips() {
    let cam = camera(30.0);
    for p in frame_points() {
        assert_close(cam.undistort(cam.distort(p)), p, 1e-2);
    }
}

#[test]
fn above_horizon_is_none() {
    let cam = camera(5.0);
    assert_eq!(cam.image_to_ground([960.0, 0.0]), None);
    assert!(cam.image_to_ground([960.0, 1079.0]).is_some());
}

#[test]
fn range_error_matches_spec() {
    let cam = camera(30.0);
    let near = |got: f32, want: f32| assert!((got - want).abs() <= 0.2 * want, "{got} vs {want}");
    near(cam.range_error_per_px_m(10.0), 0.024);
    near(cam.range_error_per_px_m(25.0), 0.149);
    let detector = PinholeCamera { f_px: 300.0, ..cam };
    near(detector.range_error_per_px_m(25.0), 0.69);
}

fn assert_projections_reject(cam: &PinholeCamera) {
    assert_eq!(cam.image_to_ground([960.0, 900.0]), None, "{cam:?}");
    assert_eq!(cam.ground_to_image([0.0, 5.0]), None, "{cam:?}");
}

#[test]
fn new_accepts_a_sane_calibration() {
    let cam = PinholeCamera::new(1400.0, [960.0, 540.0], [-0.2, 0.05], 3.0, 0.5, 0.0);
    assert_eq!(cam.map(|c| c.f_px), Ok(1400.0));
    assert!(PinholeCamera::new(1400.0, [0.0, 0.0], [0.0, 0.0], 3.0, FRAC_PI_2, PI).is_ok());
    assert!(PinholeCamera::new(1400.0, [0.0, 0.0], [0.0, 0.0], 3.0, -FRAC_PI_2, -PI).is_ok());
}

#[test]
fn non_finite_fields_are_rejected() {
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let base = camera(30.0);
        let broken = [
            PinholeCamera { f_px: bad, ..base },
            PinholeCamera { cx: bad, ..base },
            PinholeCamera { cy: bad, ..base },
            PinholeCamera { k1: bad, ..base },
            PinholeCamera { k2: bad, ..base },
            PinholeCamera {
                height_m: bad,
                ..base
            },
            PinholeCamera {
                tilt_rad: bad,
                ..base
            },
            PinholeCamera {
                roll_rad: bad,
                ..base
            },
        ];
        for cam in broken {
            assert!(
                matches!(cam.validate(), Err(CalibError::NonFinite { .. })),
                "{cam:?}"
            );
            assert_projections_reject(&cam);
        }
    }
}

#[test]
fn non_positive_focal_length_and_height_are_rejected() {
    for bad in [0.0, -1.0] {
        let base = camera(30.0);
        for cam in [
            PinholeCamera { f_px: bad, ..base },
            PinholeCamera {
                height_m: bad,
                ..base
            },
        ] {
            assert!(
                matches!(cam.validate(), Err(CalibError::OutOfRange { .. })),
                "{cam:?}"
            );
            assert_projections_reject(&cam);
        }
    }
}

#[test]
fn out_of_range_angles_and_distortion_are_rejected() {
    let base = camera(30.0);
    let broken = [
        PinholeCamera {
            tilt_rad: FRAC_PI_2 + 0.01,
            ..base
        },
        PinholeCamera {
            tilt_rad: -FRAC_PI_2 - 0.01,
            ..base
        },
        PinholeCamera {
            roll_rad: PI + 0.01,
            ..base
        },
        PinholeCamera {
            roll_rad: -PI - 0.01,
            ..base
        },
        PinholeCamera { k1: 11.0, ..base },
        PinholeCamera { k2: -11.0, ..base },
    ];
    for cam in broken {
        assert!(
            matches!(cam.validate(), Err(CalibError::OutOfRange { .. })),
            "{cam:?}"
        );
        assert_projections_reject(&cam);
    }
}

#[test]
fn new_reports_the_offending_field() {
    let err = PinholeCamera::new(0.0, [0.0, 0.0], [0.0, 0.0], 3.0, 0.5, 0.0).unwrap_err();
    assert_eq!(err, CalibError::OutOfRange { field: "f_px" });
    assert!(err.to_string().contains("f_px"));
    let err = PinholeCamera::new(1400.0, [f32::NAN, 0.0], [0.0, 0.0], 3.0, 0.5, 0.0).unwrap_err();
    assert_eq!(err, CalibError::NonFinite { field: "cx" });
    assert!(err.to_string().contains("cx"));
}

#[test]
fn non_finite_inputs_give_none() {
    let cam = camera(30.0);
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert_eq!(cam.image_to_ground([bad, 900.0]), None);
        assert_eq!(cam.image_to_ground([960.0, bad]), None);
        assert_eq!(cam.ground_to_image([bad, 5.0]), None);
        assert_eq!(cam.ground_to_image([0.0, bad]), None);
    }
}

#[test]
fn overflowing_results_give_none() {
    let cam = camera(30.0);
    assert_eq!(cam.ground_to_image([f32::MAX, 5.0]), None);
    let tiny_focal = PinholeCamera {
        f_px: f32::MIN_POSITIVE,
        ..cam
    };
    assert_eq!(tiny_focal.image_to_ground([960.0, 900.0]), None);
}
