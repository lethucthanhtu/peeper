use super::*;

fn pano() -> Panorama {
    Panorama::generate(5, 1200, 600)
}

#[test]
fn the_view_centre_shows_the_pose_direction() {
    let p = pano();
    let geo = FrameGeometry::from_hfov(64, 36, 60.0);
    let img = render_view(&p, &Pose::new(40.0, 10.0), &geo, &ViewOptions::default());
    let expect = p.sample(40.0, 10.0);
    let got = img.get_pixel(32, 18).0;
    assert!(
        (f32::from(got[0]) - expect[0]).abs() < 12.0,
        "centre pixel is within a pixel of the target"
    );
}

#[test]
fn panning_right_shifts_content_left() {
    let p = pano();
    let geo = FrameGeometry::from_hfov(120, 68, 60.0);
    let a = render_view(&p, &Pose::new(0.0, 0.0), &geo, &ViewOptions::default());
    let b = render_view(&p, &Pose::new(10.0, 0.0), &geo, &ViewOptions::default());
    // 10 degrees is about 20 px: b(x) is a(x + s) for the s that fits best, near 20.
    let error_at = |s: u32| {
        let mut err = 0.0;
        for y in 10..58 {
            for x in 10..90 {
                err +=
                    (f32::from(b.get_pixel(x, y)[1]) - f32::from(a.get_pixel(x + s, y)[1])).abs();
            }
        }
        err / (48.0 * 80.0)
    };
    let (best, err) = (14..=26)
        .map(|s| (s, error_at(s)))
        .min_by(|x, y| x.1.total_cmp(&y.1))
        .expect("shifts");
    assert!((18..=23).contains(&best), "best shift {best}");
    assert!(
        err < error_at(5) / 2.0,
        "the best shift ({err}) beats a wrong one"
    );
}

#[test]
fn options_change_the_picture_deterministically() {
    let p = pano();
    let geo = FrameGeometry::from_hfov(64, 36, 60.0);
    let plain = render_view(&p, &Pose::new(0.0, 0.0), &geo, &ViewOptions::default());
    let opts = ViewOptions {
        noise_sigma: 4.0,
        vignette: 0.4,
        gain: 0.8,
        seed: 9,
    };
    let a = render_view(&p, &Pose::new(0.0, 0.0), &geo, &opts);
    let b = render_view(&p, &Pose::new(0.0, 0.0), &geo, &opts);
    assert_eq!(a.as_raw(), b.as_raw());
    assert_ne!(a.as_raw(), plain.as_raw());
    assert!(a.get_pixel(0, 0)[1] < plain.get_pixel(0, 0)[1] || a.get_pixel(0, 0)[1] < 60);
}
