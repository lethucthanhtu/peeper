use super::*;
use crate::homography::Homography;

/// Tiny LCG for test data only.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

fn truth() -> Homography {
    Homography([
        [0.9, -0.2, 40.0],
        [0.15, 1.1, -25.0],
        [0.0002, -0.0001, 1.0],
    ])
}

/// 100 pairs, `outliers` of them with a random destination; others get +-0.2 px noise.
fn pairs(outliers: usize) -> Vec<([f64; 2], [f64; 2])> {
    let h = truth();
    let mut rng = Lcg(7);
    (0..100)
        .map(|i| {
            let src = [rng.next() * 1000.0, rng.next() * 600.0];
            let dst = if i < outliers {
                [rng.next() * 1000.0, rng.next() * 600.0]
            } else {
                let d = h.apply(src).unwrap();
                [
                    d[0] + (rng.next() - 0.5) * 0.4,
                    d[1] + (rng.next() - 0.5) * 0.4,
                ]
            };
            (src, dst)
        })
        .collect()
}

fn run(data: &[([f64; 2], [f64; 2])], seed: u64) -> Option<(Homography, Vec<usize>)> {
    ransac(
        data,
        4,
        Homography::from_points,
        |m, &(s, d)| match m.apply(s) {
            Some(p) => ((p[0] - d[0]).hypot(p[1] - d[1])) as f32,
            None => f32::INFINITY,
        },
        1.0,
        200,
        seed,
    )
}

#[test]
fn ransac_homography_with_30pct_outliers_recovers_within_0_5px() {
    let data = pairs(30);
    let (model, inliers) = run(&data, 1).expect("a model");
    assert!(inliers.len() >= 65, "inliers {}", inliers.len());
    assert!(inliers.iter().all(|&i| i >= 30), "an outlier was accepted");
    let truth = truth();
    for x in 0..5 {
        for y in 0..4 {
            let p = [f64::from(x) * 220.0 + 30.0, f64::from(y) * 170.0 + 20.0];
            let (a, b) = (model.apply(p).unwrap(), truth.apply(p).unwrap());
            assert!((a[0] - b[0]).hypot(a[1] - b[1]) < 0.5, "{a:?} vs {b:?}");
        }
    }
}

#[test]
fn ransac_is_deterministic_for_seed() {
    let data = pairs(30);
    let a = run(&data, 42).expect("a model");
    let b = run(&data, 42).expect("a model");
    assert_eq!(a.0, b.0);
    assert_eq!(a.1, b.1);
}

#[test]
fn too_few_samples_or_no_rounds_is_none() {
    let data = pairs(0);
    assert!(
        run(&data[..3], 1).is_none(),
        "fewer samples than the model needs"
    );
    let none = ransac(&data, 4, Homography::from_points, |_, _| 0.0, 1.0, 0, 1);
    assert!(none.is_none(), "zero rounds");
}
