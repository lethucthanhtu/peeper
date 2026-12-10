use super::*;
use crate::geom::Pose;
use crate::stitch::render::layout::plan_layout;
use std::time::Duration;

fn flat(w: u32, h: u32, v: u8) -> RgbImage {
    RgbImage::from_pixel(w, h, Rgb([v, v, v]))
}

#[test]
fn layout_covers_a_sweep_across_180_degrees_as_one_range() {
    let rots: Vec<Mat3> = [150.0, 180.0, -150.0]
        .iter()
        .map(|&y| Pose::new(y, 0.0).rotation())
        .collect();
    let eq = plan_layout(&rots, 640, 360, 554.0);
    assert!(
        (eq.yaw_max_deg - eq.yaw_min_deg - 120.0).abs() < 5.0,
        "{eq:?}"
    );
    assert!(eq.yaw_max_deg > 180.0, "continues past 180");
    assert!(eq.pitch_max_deg > 15.0 && eq.pitch_min_deg < -15.0);
    assert!(eq.width <= MAX_WIDTH_FOR_TESTS && eq.height > 0);
}

const MAX_WIDTH_FOR_TESTS: u32 = 8192;

#[test]
fn a_full_circle_starts_at_minus_180() {
    let rots: Vec<Mat3> = (0..6)
        .map(|k| Pose::new(f64::from(k) * 60.0, 0.0).rotation())
        .collect();
    let eq = plan_layout(&rots, 640, 360, 554.0);
    assert_eq!((eq.yaw_min_deg, eq.yaw_max_deg), (-180.0, 180.0));
}

#[test]
fn gain_compensation_evens_out_two_exposures_and_grey_rects_are_filled() {
    let (a, b) = (flat(200, 100, 100), flat(200, 100, 130));
    let frames = [
        Placed {
            image: &a,
            rotation: Pose::new(-10.0, 0.0).rotation(),
            focal: 200.0,
        },
        Placed {
            image: &b,
            rotation: Pose::new(10.0, 0.0).rotation(),
            focal: 200.0,
        },
    ];
    let rots = [frames[0].rotation, frames[1].rotation];
    let eq = plan_layout(&rots, 200, 100, 200.0);
    let budget = Budget::new(Duration::from_secs(30));
    let rect = crate::manifest::AngleRect {
        yaw_min: 28.0,
        yaw_max: 100.0,
        pitch_min: -90.0,
        pitch_max: 90.0,
    };
    let img = render(&frames, &eq, &[rect], &budget).expect("render");
    let left = img.get_pixel(5, eq.height / 2)[0];
    let right = img.get_pixel(eq.width / 2 + eq.width / 4, eq.height / 2)[0];
    assert!(
        (i32::from(left) - i32::from(right)).abs() < 14,
        "left {left}, right {right}: the 30 level step is mostly gone"
    );
    assert_eq!(
        img.get_pixel(eq.width - 2, eq.height / 2).0,
        [128, 128, 128],
        "excluded area is grey"
    );
}
