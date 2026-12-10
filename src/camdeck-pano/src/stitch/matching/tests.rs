use super::*;

fn feature(seed: u64, x: f64) -> Feature {
    let mut rng = fastrand::Rng::with_seed(seed);
    Feature {
        pos: [x, 0.0],
        desc: core::array::from_fn(|_| rng.u64(..)),
    }
}

#[test]
fn identical_descriptors_match_and_noise_is_rejected() {
    let a: Vec<Feature> = (0..30).map(|i| feature(i, i as f64)).collect();
    let mut b: Vec<Feature> = (0..30)
        .rev()
        .map(|i| feature(i, 100.0 + i as f64))
        .collect();
    // Flip a few bits of one descriptor: still the clear best match.
    b[3].desc[0] ^= 0b1011;
    let m = match_features(&a, &b);
    assert_eq!(m.len(), 30);
    for (i, j) in m {
        assert_eq!(29 - i, j, "a[{i}] pairs with its twin");
    }
    let unrelated: Vec<Feature> = (100..130).map(|i| feature(i, 0.0)).collect();
    assert!(
        match_features(&a, &unrelated).is_empty(),
        "random descriptors are about 128 bits apart"
    );
}

#[test]
fn ambiguous_matches_fail_the_ratio_test_and_tiny_sets_are_safe() {
    let a = vec![feature(1, 0.0)];
    let b = vec![feature(1, 0.0), feature(1, 5.0)];
    assert!(
        match_features(&a, &b).is_empty(),
        "two identical candidates are ambiguous"
    );
    assert!(match_features(&a, &[feature(1, 0.0)]).is_empty());
    assert!(match_features(&[], &b).is_empty());
}
