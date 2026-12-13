//! `apply_sketch`: the sketch added on a copy of the map, for showing.

use super::*;

fn owner(placement: Sketch) -> BTreeMap<CameraKey, SketchCue> {
    BTreeMap::from([(
        cam("a"),
        SketchCue {
            placement,
            by_owner: true,
        },
    )])
}

fn applied(site: &SiteFile, sketch: &BTreeMap<CameraKey, SketchCue>) -> SiteFile {
    let mut out = site.clone();
    apply_sketch(&mut out, sketch);
    out
}

#[test]
fn a_camera_with_no_estimate_gets_the_one_its_position_gives() {
    let site = site(&[("a", 20.0, 4.0), ("b", 5.0, 4.0)]);
    let out = applied(&site, &BTreeMap::new());
    assert_eq!(mounts(&out)[&cam("a")].mount, Mount::Outdoor);
    assert_eq!(mounts(&out)[&cam("b")].mount, Mount::Indoor);
    assert!(mounts(&site).is_empty(), "the map itself is not changed");
}

#[test]
fn the_sketch_decides_a_camera_the_position_cannot_tell() {
    let site = site(&[("a", 10.1, 4.0)]);
    assert!(mounts(&applied(&site, &BTreeMap::new())).is_empty());
    let out = applied(&site, &owner(Sketch::Outside));
    let a = &mounts(&out)[&cam("a")];
    assert_eq!(a.mount, Mount::Outdoor);
    assert!((a.confidence - 0.76).abs() < 0.01, "{a:?}");
    assert_eq!(a.basis.xy, [10.1, 4.0]);
}

#[test]
fn a_sketch_on_the_wall_says_nothing() {
    let site = site(&[("a", 10.1, 4.0)]);
    assert!(mounts(&applied(&site, &owner(Sketch::OnWall))).is_empty());
}

#[test]
fn a_sketch_that_disagrees_lowers_the_confidence() {
    let mut site = site(&[("a", 10.1, 4.0)]);
    let spatial = site.spatial.as_mut().expect("spatial");
    spatial.mounts.insert(cam("a"), stored(Mount::Outdoor, 0.7));
    let out = applied(&site, &owner(Sketch::Inside));
    let a = &mounts(&out)[&cam("a")];
    assert_eq!(a.mount, Mount::Outdoor);
    assert!(a.confidence < 0.4, "{a:?}");
}

#[test]
fn a_camera_the_owner_answered_for_is_left_alone() {
    let mut site = site(&[("a", 10.1, 4.0)]);
    let spatial = site.spatial.as_mut().expect("spatial");
    spatial.set_mount_fact(cam("a"), Mount::Indoor);
    let out = applied(&site, &owner(Sketch::Outside));
    assert!(mounts(&out).is_empty());
    let spatial = out.spatial.as_ref().expect("spatial");
    assert_eq!(spatial.mount_of(&cam("a")), Mount::Indoor);
}

#[test]
fn a_map_without_a_spatial_section_stays_as_it_is() {
    let mut site = site(&[("a", 20.0, 4.0)]);
    site.spatial = None;
    assert_eq!(applied(&site, &owner(Sketch::Outside)).spatial, None);
}
