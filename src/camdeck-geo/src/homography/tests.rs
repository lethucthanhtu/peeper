use super::*;

fn assert_close(a: [f64; 2], b: [f64; 2], tol: f64) {
    assert!(
        (a[0] - b[0]).abs() < tol && (a[1] - b[1]).abs() < tol,
        "{a:?} vs {b:?}"
    );
}

/// A mild perspective warp with rotation, scale and translation.
pub(crate) fn truth() -> Homography {
    Homography([
        [0.9, -0.2, 40.0],
        [0.15, 1.1, -25.0],
        [0.0002, -0.0001, 1.0],
    ])
}

#[test]
fn homography_from_4_exact_points() {
    let h = truth();
    let src = [[0.0, 0.0], [640.0, 0.0], [640.0, 480.0], [0.0, 480.0]];
    let pairs: Vec<_> = src.iter().map(|&p| (p, h.apply(p).unwrap())).collect();
    let fit = Homography::from_points(&pairs).expect("4 exact points fit");
    for p in [[10.0, 20.0], [320.0, 240.0], [600.0, 450.0], [100.0, 400.0]] {
        assert_close(fit.apply(p).unwrap(), h.apply(p).unwrap(), 1e-6);
    }
}

#[test]
fn degenerate_collinear_points_return_none() {
    let line: Vec<_> = (0..6)
        .map(|i| {
            let t = f64::from(i) * 10.0;
            ([t, 2.0 * t + 5.0], [t + 1.0, t * 3.0])
        })
        .collect();
    assert!(Homography::from_points(&line).is_none());
    assert!(
        Homography::from_points(&line[..3]).is_none(),
        "fewer than 4 pairs"
    );
    let same = vec![([1.0, 1.0], [2.0, 2.0]); 5];
    assert!(
        Homography::from_points(&same).is_none(),
        "coincident points"
    );
    let bad = [([f64::NAN, 0.0], [0.0, 0.0]); 4];
    assert!(Homography::from_points(&bad).is_none(), "non-finite input");
}

#[test]
fn apply_at_infinity_is_none() {
    let h = Homography([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 0.0]]);
    assert!(h.apply([1.0, 1.0]).is_none());
}
