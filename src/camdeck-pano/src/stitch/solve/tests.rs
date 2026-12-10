use super::*;
use crate::geom::mat3::transpose;
use crate::geom::{FrameGeometry, Pose};
use camdeck_geo::homography::Homography;

fn pair_from_poses(i: usize, j: usize, poses: &[Pose], f: f64, noise: f64) -> PairMatch {
    // Project a grid of world directions into both frames and keep those visible in both.
    let mut points = Vec::new();
    let mut rng = fastrand::Rng::with_seed((i * 31 + j) as u64);
    for a in 0..14 {
        for b in 0..8 {
            let d = crate::geom::frame::direction(
                -80.0 + a as f64 * 12.0 + poses[i].yaw,
                -20.0 + b as f64 * 5.0,
            );
            let geo = FrameGeometry {
                width: 1024,
                height: 576,
                focal_px: f,
            };
            let project = |p: &Pose| {
                let local = crate::geom::mat3::mul_vec(&transpose(&p.rotation()), d);
                (local[2] > 0.1).then(|| [local[0] / local[2] * f, local[1] / local[2] * f])
            };
            let (Some(p), Some(q)) = (project(&poses[i]), project(&poses[j])) else {
                continue;
            };
            let inside = |x: [f64; 2]| {
                x[0].abs() < f64::from(geo.width) / 2.0 && x[1].abs() < f64::from(geo.height) / 2.0
            };
            if inside(p) && inside(q) {
                let n = |r: &mut fastrand::Rng| (r.f64() - 0.5) * noise;
                points.push((
                    [p[0] + n(&mut rng), p[1] + n(&mut rng)],
                    [q[0] + n(&mut rng), q[1] + n(&mut rng)],
                ));
            }
        }
    }
    let homography = Homography::from_points(&points).expect("homography");
    PairMatch {
        i,
        j,
        homography,
        points,
    }
}

fn chain(poses: &[Pose], f: f64, noise: f64) -> Vec<PairMatch> {
    (0..poses.len() - 1)
        .map(|i| pair_from_poses(i, i + 1, poses, f, noise))
        .collect()
}

#[test]
fn components_group_connected_frames() {
    let poses = [Pose::new(0.0, 0.0); 5];
    let pairs = vec![
        pair_from_poses(0, 1, &poses, 600.0, 0.0),
        pair_from_poses(1, 2, &poses, 600.0, 0.0),
    ];
    assert_eq!(components(5, &pairs), vec![vec![0, 1, 2], vec![3], vec![4]]);
    assert_eq!(components(2, &[]), vec![vec![0], vec![1]]);
}

#[test]
fn a_noisy_chain_is_solved_to_within_a_fraction_of_a_degree() {
    let f = 600.0;
    let truth: Vec<Pose> = (0..6)
        .map(|k| Pose {
            yaw: 10.0 + 28.0 * k as f64,
            pitch: 2.0,
            roll: 0.0,
        })
        .collect();
    let pairs = chain(&truth, f, 1.0);
    // The prior focal is 8% off; the solver must find the real one.
    let solution = solve(6, &pairs, f * 1.08).expect("solution");
    assert!(
        (solution.focal - f).abs() / f < 0.03,
        "focal {}",
        solution.focal
    );
    // Relative yaw between neighbours matches the truth.
    for k in 0..5 {
        let a = Pose::from_rotation(&solution.rotations[k]);
        let b = Pose::from_rotation(&solution.rotations[k + 1]);
        assert!(
            ((b.yaw - a.yaw) - 28.0).abs() < 0.3,
            "step {k}: {}",
            b.yaw - a.yaw
        );
    }
    assert!(
        Pose::from_rotation(&solution.rotations[0]).yaw.abs() < 1e-6,
        "frame 0 is the reference"
    );
    assert!(solution.confidence.iter().all(|c| *c > 0.3));
}

#[test]
fn contradicting_pairs_are_refused() {
    let f = 600.0;
    let truth: Vec<Pose> = (0..4).map(|k| Pose::new(30.0 * k as f64, 0.0)).collect();
    let mut pairs = chain(&truth, f, 0.5);
    // A loop closing pair that claims frames 0 and 3 are 40 degrees apart.
    let lie = [
        Pose::new(0.0, 0.0),
        Pose::new(0.0, 0.0),
        Pose::new(0.0, 0.0),
        Pose::new(5.0, 0.0),
    ];
    pairs.push(pair_from_poses(0, 3, &lie, f, 0.5));
    let r = solve(4, &pairs, f);
    assert!(
        matches!(r, Err(StitchError::Inconsistent { .. })),
        "{:?}",
        r.map(|s| (s.focal, s.confidence))
    );
}
