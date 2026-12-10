use super::*;

fn cand(t: [f64; 2], yaw: f64, sigma: f64) -> Link {
    Link {
        t,
        yaw,
        scale: 1.0,
        cov: [[sigma * sigma, 0.0], [0.0, sigma * sigma]],
        yaw_var: 0.05 * 0.05,
        method: Method::SharedFeatures,
        yaw_seen: true,
        pivot: [0.0, 0.0],
    }
}

fn dist(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

#[test]
fn nothing_to_fuse_gives_none() {
    assert!(fuse(&[]).is_none());
}

#[test]
fn one_wrong_link_among_agreeing_ones_is_dropped() {
    let good = [10.0, 5.0];
    let cands = [
        cand([10.2, 5.1], 0.30, 0.5),
        cand([9.9, 4.8], 0.31, 0.6),
        cand([10.1, 5.2], 0.29, 0.7),
        // A wrong pairing: tighter than any good link and 20 m away.
        cand([28.0, -6.0], 1.4, 0.2),
    ];
    let out = fuse(&cands).expect("candidates fuse");
    assert!(dist(out.t, good) < 0.5, "{:?}", out.t);
    assert!((out.yaw - 0.30).abs() < 0.05, "yaw {}", out.yaw);
}

#[test]
fn agreeing_links_average_by_information() {
    let out =
        fuse(&[cand([0.0, 0.0], 0.0, 0.5), cand([1.0, 0.0], 0.0, 1.0)]).expect("candidates fuse");
    // Weights 4 : 1, so the mean is a fifth of the way to the looser link.
    assert!((out.t[0] - 0.2).abs() < 1e-6, "{:?}", out.t);
    assert!(trace(out.cov) < 2.0 * 0.25, "fused cov {:?}", out.cov);
}

#[test]
fn headings_average_across_the_wrap() {
    let pi = core::f64::consts::PI;
    let out = fuse(&[
        cand([0.0, 0.0], pi - 0.02, 0.5),
        cand([0.0, 0.0], -pi + 0.02, 0.5),
    ])
    .expect("candidates fuse");
    assert!(wrap(out.yaw - pi).abs() < 1e-6, "yaw {}", out.yaw);
}

#[test]
fn a_shared_link_makes_the_fused_method_shared() {
    let mut transit = cand([0.0, 0.0], 0.0, 2.0);
    transit.method = Method::Transit;
    let out = fuse(&[transit, cand([0.5, 0.0], 0.0, 0.5)]).expect("candidates fuse");
    assert_eq!(out.method, Method::SharedFeatures);
    let alone = fuse(&[transit]).expect("one candidate fuses");
    assert_eq!(alone.method, Method::Transit);
}

#[test]
fn far_apart_or_turned_links_disagree() {
    let a = cand([0.0, 0.0], 0.0, 0.5);
    assert!(agree(&a, &cand([1.0, 0.0], 0.0, 0.5)));
    assert!(!agree(&a, &cand([6.0, 0.0], 0.0, 0.5)));
    assert!(!agree(&a, &cand([0.0, 0.0], 1.0, 0.5)));
}
