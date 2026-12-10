use super::*;
use crate::geom::mat3::{Mat3, mul, transpose};
use crate::geom::{FrameGeometry, Pose};

/// The homography of a pure rotation `R` for focal `f` on centred pixels: `K R^T-style`.
fn rotation_homography(f: f64, from: &Pose, to: &Pose) -> Homography {
    let rel: Mat3 = mul(&transpose(&to.rotation()), &from.rotation());
    let k = [[f, 0.0, 0.0], [0.0, f, 0.0], [0.0, 0.0, 1.0]];
    let k_inv = [[1.0 / f, 0.0, 0.0], [0.0, 1.0 / f, 0.0], [0.0, 0.0, 1.0]];
    let m = mul(&mul(&k, &rel), &k_inv);
    let s = m[2][2];
    Homography(m.map(|r| r.map(|v| v / s)))
}

#[test]
fn focal_is_recovered_from_a_pan_and_from_a_pan_with_tilt() {
    let geo = FrameGeometry::from_hfov(640, 360, 70.0);
    for to in [
        Pose::new(25.0, 0.0),
        Pose::new(30.0, 8.0),
        Pose::new(-35.0, -6.0),
    ] {
        let h = rotation_homography(geo.focal_px, &Pose::new(0.0, 0.0), &to);
        let f = focal_from_homography(&h).expect("estimate");
        assert!(
            (f - geo.focal_px).abs() / geo.focal_px < 1e-6,
            "{to:?}: {f} vs {}",
            geo.focal_px
        );
    }
}

#[test]
fn a_homography_that_barely_moved_gives_no_focal() {
    let h = rotation_homography(400.0, &Pose::new(0.0, 0.0), &Pose::new(0.0, 0.0));
    assert!(focal_from_homography(&h).is_none());
}

#[test]
fn too_few_matches_give_no_pair() {
    let few: Vec<Feature> = (0..10)
        .map(|i| Feature {
            pos: [i as f64, 0.0],
            desc: [i as u64; 4],
        })
        .collect();
    assert!(register_pair(0, &few, 1, &few, 1).is_none());
}
