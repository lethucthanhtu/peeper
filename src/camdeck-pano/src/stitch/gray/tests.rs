use super::*;

fn ramp(w: usize, h: usize) -> Gray {
    Gray {
        width: w,
        height: h,
        data: (0..w * h)
            .map(|i| ((i % w) as f32) * 2.0 + (i / w) as f32)
            .collect(),
    }
}

#[test]
fn bilinear_sampling_interpolates_and_clamps() {
    let g = ramp(8, 8);
    assert!((g.sample(2.5, 0.0) - 5.0).abs() < 1e-5);
    assert_eq!(g.sample(-5.0, -5.0), g.at(0, 0));
    assert_eq!(g.sample(50.0, 50.0), g.at(7, 7));
}

#[test]
fn downscale_halves_and_keeps_the_mean() {
    let g = ramp(64, 32);
    let d = g.downscaled_to_width(32);
    assert_eq!((d.width, d.height), (32, 16));
    let mean = |x: &Gray| x.data.iter().sum::<f32>() / x.data.len() as f32;
    assert!((mean(&g) - mean(&d)).abs() < 1.5);
    assert_eq!(g.downscaled_to_width(100).width, 64);
}

#[test]
fn blur_keeps_flat_pictures_and_softens_an_impulse() {
    let flat = Gray {
        width: 9,
        height: 9,
        data: vec![40.0; 81],
    };
    assert!(
        flat.blurred(1.5)
            .data
            .iter()
            .all(|v| (v - 40.0).abs() < 1e-3)
    );
    let mut spike = Gray {
        width: 9,
        height: 9,
        data: vec![0.0; 81],
    };
    spike.data[40] = 255.0;
    let b = spike.blurred(1.0);
    assert!(b.at(4, 4) < 255.0 && b.at(4, 4) > b.at(4, 5) && b.at(4, 5) > 0.0);
}

#[test]
fn the_cylinder_is_the_identity_at_the_centre_and_inverts_with_uncylinder() {
    let g = ramp(64, 48);
    let c = g.cylindrical(60.0);
    assert!((c.at(c.width / 2, 24) - g.at(32, 24)).abs() < 3.0);
    let (x, y) = uncylinder(60.0, 0.0, 10.0);
    assert!(x.abs() < 1e-9 && (y - 10.0).abs() < 1e-9);
    let (x, _) = uncylinder(60.0, 60.0 * 0.5, 0.0);
    assert!((x - 60.0 * 0.5f64.tan()).abs() < 1e-9);
}
