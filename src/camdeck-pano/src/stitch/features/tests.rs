use super::*;

/// A bright square on a dark noisy field: four strong corners.
fn square_scene() -> Gray {
    let (w, h) = (128usize, 96usize);
    let mut data = vec![40.0f32; w * h];
    for y in 30..60 {
        for x in 40..80 {
            data[y * w + x] = 220.0;
        }
    }
    Gray {
        width: w,
        height: h,
        data,
    }
}

#[test]
fn fast_finds_the_square_corners_and_nothing_on_flat_ground() {
    let img = square_scene();
    let found = corners(&img, &FeatureConfig::default());
    assert!(found.len() >= 4);
    for &(cx, cy) in &[(40usize, 30usize), (79, 30), (40, 59), (79, 59)] {
        assert!(
            found
                .iter()
                .any(|&(x, y)| x.abs_diff(cx) <= 2 && y.abs_diff(cy) <= 2),
            "corner {cx},{cy}"
        );
    }
    let flat = Gray {
        width: 128,
        height: 96,
        data: vec![90.0; 128 * 96],
    };
    assert!(corners(&flat, &FeatureConfig::default()).is_empty());
}

#[test]
fn descriptors_are_stable_for_the_same_patch_and_differ_between_patches() {
    let img = square_scene().blurred(2.0);
    let pairs = brief_pairs();
    assert_eq!(pairs.len(), 256);
    let a = describe(&img, 40, 30, &pairs);
    assert_eq!(a, describe(&img, 40, 30, &pairs));
    let b = describe(&img, 79, 59, &pairs);
    assert!(
        hamming(&a, &b) > 20,
        "different corners must not look alike"
    );
    assert_eq!(hamming(&a, &a), 0);
}

#[test]
fn extraction_skips_masks_and_the_border() {
    let img = square_scene();
    let all = extract(&img, 100.0, &[], &FeatureConfig::default());
    assert!(!all.is_empty());
    assert!(
        all.iter()
            .all(|f| f.pos[0].abs() < 64.0 - 16.0 && f.pos[1].abs() < 48.0 - 16.0)
    );
    // Mask the whole square: no corner is left.
    let mask = MaskBox {
        x: 0.25,
        y: 0.25,
        w: 0.5,
        h: 0.5,
        class: crate::manifest::MaskClass::Person,
    };
    assert!(extract(&img, 100.0, &[mask], &FeatureConfig::default()).is_empty());
}
