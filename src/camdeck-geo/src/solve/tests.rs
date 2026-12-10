use super::*;

/// Tiny LCG for test data only.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> f32 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }

    /// Uniform in `-1..1`.
    fn signed(&mut self) -> f32 {
        self.next() * 2.0 - 1.0
    }
}

/// Maps a point of camera 1's frame into camera 0's frame (truth for the tests).
fn truth() -> Similarity2 {
    Similarity2 {
        tx: 14.0,
        ty: 9.0,
        yaw: 0.45,
        scale: 1.0,
    }
}

fn to_a(p: [f32; 2]) -> [f32; 2] {
    let t = truth();
    let (s, c) = t.yaw.sin_cos();
    [
        t.scale * (p[0] * c + p[1] * s) + t.tx,
        t.scale * (-p[0] * s + p[1] * c) + t.ty,
    ]
}

fn to_b(p: [f32; 2]) -> [f32; 2] {
    let t = truth();
    let (s, c) = t.yaw.sin_cos();
    let q = [(p[0] - t.tx) / t.scale, (p[1] - t.ty) / t.scale];
    [q[0] * c - q[1] * s, q[0] * s + q[1] * c]
}

pub(super) fn dist(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// 30 shared points, 3 of them (10 %) with a wrong match.
fn shared_points() -> PairEvidence {
    let mut rng = Lcg(5);
    let pairs = (0..30)
        .map(|i| {
            let world = [rng.next() * 20.0, rng.next() * 20.0];
            let mut b = to_b(world);
            b = [b[0] + rng.signed() * 0.15, b[1] + rng.signed() * 0.15];
            if i % 10 == 0 {
                b = [rng.next() * 20.0 - 10.0, rng.next() * 20.0 - 10.0];
            }
            (world, b)
        })
        .collect();
    PairEvidence::SharedPoints(pairs)
}

/// 12 walk-throughs at 1.3 +- 0.2 m/s from camera 0's view into camera 1's view, entering it
/// 5 m in front of camera 1. Returns the evidence and the walking direction in camera 0's frame.
fn transit() -> (PairEvidence, [f32; 2]) {
    let dir_a = 0.1_f32;
    let u = [dir_a.sin(), dir_a.cos()];
    let gap = 12.0;
    let entry_world = to_a([1.0, 5.0]);
    let exit_a = [entry_world[0] - gap * u[0], entry_world[1] - gap * u[1]];
    let mut rng = Lcg(11);
    let seconds = (0..12).map(|_| gap / (1.3 + 0.2 * rng.signed())).collect();
    let ev = PairEvidence::Transit {
        exit_a,
        dir_a,
        entry_b: to_b(entry_world),
        dir_b: dir_a - truth().yaw,
        seconds,
    };
    (ev, u)
}

#[test]
fn shared_points_recover_pose_within_0_5m() {
    let out = solve_poses(2, &[(0, 1, shared_points())]);
    let anchor = out[0].expect("camera 0 is placed");
    assert_eq!(anchor.position.value, [0.0, 0.0]);
    let cam = out[1].expect("camera 1 is linked");
    let t = truth();
    assert!(
        dist(cam.position.value, [t.tx, t.ty]) < 0.5,
        "{:?}",
        cam.position.value
    );
    assert!((cam.yaw - t.yaw).abs() < 0.05, "yaw {}", cam.yaw);
    let layout = solve_layout(2, &[(0, 1, shared_points())]);
    assert_eq!(layout[1].map(|e| e.value), Some(cam.position.value));
}

#[test]
fn transit_only_recovers_within_5m() {
    let (ev, _) = transit();
    let layout = solve_layout(2, &[(0, 1, ev)]);
    let t = truth();
    let cam = layout[1].expect("camera 1 is linked");
    assert!(dist(cam.value, [t.tx, t.ty]) < 5.0, "{:?}", cam.value);
}

#[test]
fn solve_leaves_unlinked_pair_without_evidence() {
    let layout = solve_layout(3, &[(0, 1, shared_points())]);
    assert!(layout[0].is_some() && layout[1].is_some());
    assert!(layout[2].is_none());
}

#[test]
fn transit_position_cov_is_not_round() {
    let (ev, u) = transit();
    let layout = solve_layout(2, &[(0, 1, ev)]);
    let cov = layout[1].expect("camera 1 is linked").cov;
    let along = quad(cov, u);
    let across = quad(cov, [u[1], -u[0]]);
    assert!(along > 1.5 * across, "along {along} across {across}");
}

/// `v^T C v` for a 2x2 matrix.
fn quad(c: [[f32; 2]; 2], v: [f32; 2]) -> f32 {
    v[0] * (c[0][0] * v[0] + c[0][1] * v[1]) + v[1] * (c[1][0] * v[0] + c[1][1] * v[1])
}

/// Noise-free shared points for a camera whose frame maps into its neighbour's by `t`.
fn exact_points(t: Similarity2) -> Vec<([f32; 2], [f32; 2])> {
    let (s, c) = t.yaw.sin_cos();
    (0..12)
        .map(|i| {
            let b = [(i % 4) as f32 * 4.0 - 6.0, (i / 4) as f32 * 5.0 + 2.0];
            let a = [
                t.scale * (b[0] * c + b[1] * s) + t.tx,
                t.scale * (-b[0] * s + b[1] * c) + t.ty,
            ];
            (a, b)
        })
        .collect()
}

#[test]
fn chains_compose_through_the_tree() {
    let t01 = Similarity2 {
        tx: 10.0,
        ty: 5.0,
        yaw: 0.5,
        scale: 1.0,
    };
    let t12 = Similarity2 {
        tx: 3.0,
        ty: 12.0,
        yaw: -0.2,
        scale: 1.0,
    };
    // Camera 2's origin in camera 0's frame; evidence for 1-2 is given reversed.
    let expected = t01.apply([t12.tx, t12.ty]);
    let reversed: Vec<_> = exact_points(t12).into_iter().map(|(a, b)| (b, a)).collect();
    let layout = solve_layout(
        3,
        &[
            (0, 1, PairEvidence::SharedPoints(exact_points(t01))),
            (2, 1, PairEvidence::SharedPoints(reversed)),
        ],
    );
    let cam2 = layout[2].expect("camera 2 is chained").value;
    assert!(dist(cam2, expected) < 0.05, "{cam2:?} vs {expected:?}");
}

#[test]
fn reversed_evidence_places_the_other_camera() {
    let t = Similarity2 {
        tx: -7.0,
        ty: 11.0,
        yaw: -0.8,
        scale: 1.0,
    };
    // Evidence names camera 1 first: its frame is the "a" side, camera 0's the "b" side, so
    // camera 0's frame is camera 1's mapped by `t` and camera 1 sits at `t`'s translation.
    let pairs: Vec<_> = exact_points(t).into_iter().map(|(a, b)| (b, a)).collect();
    let poses = solve_poses(2, &[(1, 0, PairEvidence::SharedPoints(pairs))]);
    let cam1 = poses[1].expect("camera 1 is linked");
    assert!(
        dist(cam1.position.value, [t.tx, t.ty]) < 0.05,
        "{:?}",
        cam1.position.value
    );
    assert!((cam1.yaw - t.yaw).abs() < 0.01, "yaw {}", cam1.yaw);
}

#[test]
fn unusable_evidence_is_ignored() {
    let empty = PairEvidence::Transit {
        exit_a: [0.0, 0.0],
        dir_a: 0.0,
        entry_b: [0.0, 0.0],
        dir_b: 0.0,
        seconds: vec![],
    };
    let ev = [
        (1, 1, shared_points()),
        (0, 9, shared_points()),
        (0, 3, empty),
        (
            0,
            2,
            PairEvidence::SharedPoints(vec![([0.0, 0.0], [1.0, 1.0]); 2]),
        ),
    ];
    let layout = solve_layout(4, &ev);
    assert!(layout[0].is_some());
    assert!(layout[1..].iter().all(Option::is_none));
    assert!(solve_layout(0, &[]).is_empty());
}

/// A camera's ground point `p` (world frame) seen in the frame of a camera at pose `w`.
pub(super) fn in_frame(w: Similarity2, p: [f32; 2]) -> [f32; 2] {
    let d = [p[0] - w.tx, p[1] - w.ty];
    let (s, c) = (-w.yaw).sin_cos();
    [d[0] * c + d[1] * s, -d[0] * s + d[1] * c]
}

/// `n` noise-free ground points both cameras see, around the middle of the two.
pub(super) fn seen_by_both(wa: Similarity2, wb: Similarity2, n: usize) -> PairEvidence {
    let mid = [(wa.tx + wb.tx) / 2.0, (wa.ty + wb.ty) / 2.0];
    let pairs = (0..n)
        .map(|i| {
            let p = [
                mid[0] + (i % 5) as f32 * 1.5 - 3.0,
                mid[1] + (i / 5) as f32 * 1.5 - 3.0,
            ];
            (in_frame(wa, p), in_frame(wb, p))
        })
        .collect();
    PairEvidence::SharedPoints(pairs)
}

pub(super) fn pose(tx: f32, ty: f32, yaw: f32) -> Similarity2 {
    Similarity2 {
        tx,
        ty,
        yaw,
        scale: 1.0,
    }
}

#[test]
fn one_wrong_pairing_cannot_drag_a_camera() {
    let w = [
        pose(0.0, 0.0, 0.0),
        pose(10.0, 0.0, 0.3),
        pose(5.0, 10.0, -0.4),
        pose(0.0, 15.0, 0.8),
        pose(12.0, 14.0, -1.0),
    ];
    // Camera 2 as a wrong pairing would put it: 20 m off and turned.
    let wrong = pose(25.0, -5.0, 1.2);
    let ev = [
        (0, 1, seen_by_both(w[0], w[1], 12)),
        (0, 3, seen_by_both(w[0], w[3], 12)),
        (0, 4, seen_by_both(w[0], w[4], 12)),
        (1, 2, seen_by_both(w[1], wrong, 40)),
        (3, 2, seen_by_both(w[3], w[2], 12)),
        (4, 2, seen_by_both(w[4], w[2], 12)),
    ];
    let out = solve_poses(5, &ev);
    let cam2 = out[2].expect("camera 2 is placed");
    assert!(
        dist(cam2.position.value, [w[2].tx, w[2].ty]) < 0.5,
        "{:?}",
        cam2.position.value
    );
    assert!((cam2.yaw - w[2].yaw).abs() < 0.05, "yaw {}", cam2.yaw);
}

#[test]
fn a_weak_pairing_loses_to_a_firm_one() {
    let (truth1, wrong) = (pose(10.0, 0.0, 0.3), pose(-8.0, 6.0, -1.0));
    let ev = [
        WeightedEvidence {
            a: 0,
            b: 1,
            evidence: seen_by_both(pose(0.0, 0.0, 0.0), truth1, 12),
            confidence: 1.0,
        },
        WeightedEvidence {
            a: 0,
            b: 1,
            evidence: seen_by_both(pose(0.0, 0.0, 0.0), wrong, 40),
            confidence: 0.05,
        },
    ];
    let cam1 = solve_weighted(2, &ev)[1].expect("camera 1 is placed");
    assert!(
        dist(cam1.position.value, [truth1.tx, truth1.ty]) < 0.5,
        "{:?}",
        cam1.position.value
    );
}

#[test]
fn untrusted_evidence_is_ignored() {
    let ev = |confidence| WeightedEvidence {
        a: 0,
        b: 1,
        evidence: shared_points(),
        confidence,
    };
    for c in [0.0, -1.0, f32::NAN] {
        assert!(solve_weighted(2, &[ev(c)])[1].is_none(), "confidence {c}");
    }
    assert!(solve_weighted(2, &[ev(0.5)])[1].is_some());
}

#[test]
fn an_offset_places_the_camera_where_it_says() {
    let t = truth();
    let ev = PairEvidence::Offset {
        shift: [t.tx, t.ty],
        yaw: t.yaw,
        shift_var: 0.25,
        yaw_var: 0.01,
        pivot: [0.0, 0.0],
    };
    let placed = solve_poses(2, &[(0, 1, ev)]);
    let p = placed[1].expect("camera 1 is placed");
    assert!(dist(p.position.value, [t.tx, t.ty]) < 1e-4, "{p:?}");
    assert!((p.yaw - t.yaw).abs() < 1e-5, "{p:?}");
    assert!((p.position.cov[0][0] - 0.25).abs() < 1e-4, "{p:?}");
    assert_eq!(p.position.source, Source::Auto(crate::Method::Transit));
}

#[test]
fn an_offset_without_spread_is_ignored() {
    let ev = PairEvidence::Offset {
        shift: [1.0, 2.0],
        yaw: 0.0,
        shift_var: 0.0,
        yaw_var: 0.01,
        pivot: [0.0, 0.0],
    };
    assert!(solve_poses(2, &[(0, 1, ev)])[1].is_none());
}
