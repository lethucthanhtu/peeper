//! A 2D map that holds the owner's answers and nothing else gets no estimates.

use super::*;

/// Cameras "a" and "b" on a 2D map, where the owner said "a" is indoors.
fn answered() -> SiteFile {
    let mut site = site(&[("a", 5.0, 4.0), ("b", 20.0, 4.0)]);
    site.spatial = None;
    assert!(site.set_mount_fact(cam("a"), Mount::Indoor));
    site
}

#[test]
fn fill_adds_no_guess_to_a_2d_map_with_an_answer() {
    let mut site = answered();
    let before = site.clone();
    fill(&mut site, &cues(&[("a", sky(0.5)), ("b", sky(0.5))]));
    assert_eq!(site, before);
}

#[test]
fn the_sketch_adds_no_guess_to_a_2d_map_with_an_answer() {
    let mut site = answered();
    let before = site.clone();
    let outside = SketchCue {
        placement: Sketch::Outside,
        by_owner: true,
    };
    apply_sketch(&mut site, &BTreeMap::from([(cam("b"), outside)]));
    assert_eq!(site, before);
}

#[test]
fn a_map_with_a_building_and_an_answer_still_gets_guesses() {
    let mut site = answered();
    let spatial = site.spatial.as_mut().expect("the answer's section");
    spatial.structures = house(0.9).structures;
    apply_sketch(&mut site, &BTreeMap::new());
    assert_eq!(mounts(&site)[&cam("b")].mount, Mount::Outdoor);
}

#[test]
fn clearing_an_answer_keeps_a_section_that_holds_more() {
    let mut site = site(&[("a", 5.0, 4.0)]);
    let before = site.clone();
    assert!(site.set_mount_fact(cam("a"), Mount::Outdoor));
    assert!(site.set_mount_fact(cam("a"), Mount::Unknown));
    assert_eq!(site, before);
}
