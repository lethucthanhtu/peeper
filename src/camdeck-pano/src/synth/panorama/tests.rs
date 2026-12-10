use super::*;

#[test]
fn generation_is_deterministic_and_seed_sensitive() {
    let a = Panorama::generate(7, 1200, 600);
    let b = Panorama::generate(7, 1200, 600);
    let c = Panorama::generate(8, 1200, 600);
    assert_eq!(a.image().as_raw(), b.image().as_raw());
    assert_ne!(a.image().as_raw(), c.image().as_raw());
}

#[test]
fn the_scene_has_texture_everywhere_and_no_seam() {
    let p = Panorama::generate(3, 1200, 600);
    // Every 100 x 100 block away from the poles has real contrast.
    for by in 1..5 {
        for bx in 0..12 {
            let mut vals = Vec::new();
            for y in 0..100 {
                for x in 0..100 {
                    vals.push(f32::from(
                        p.image().get_pixel(bx * 100 + x, by * 100 + y)[0],
                    ));
                }
            }
            let mean = vals.iter().sum::<f32>() / vals.len() as f32;
            let var = vals.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / vals.len() as f32;
            assert!(var > 25.0, "block {bx},{by} is flat (variance {var})");
        }
    }
    let (left, right) = (p.sample(-179.9, 0.0), p.sample(179.9, 0.0));
    assert!((left[0] - right[0]).abs() < 60.0, "wraps around");
}

#[test]
fn sampling_wraps_yaw_and_matches_pixels() {
    let p = Panorama::generate(1, 1200, 600);
    let a = p.sample(10.0, 5.0);
    let b = p.sample(370.0, 5.0);
    for i in 0..3 {
        assert!((a[i] - b[i]).abs() < 1e-3);
    }
    let (px, py) = (700u32, 250u32);
    let yaw = (f64::from(px) + 0.5) / 1200.0 * 360.0 - 180.0;
    let pitch = 90.0 - (f64::from(py) + 0.5) / 600.0 * 180.0;
    let s = p.sample(yaw, pitch);
    assert!((s[1] - f32::from(p.image().get_pixel(px, py)[1])).abs() < 1.0);
}
