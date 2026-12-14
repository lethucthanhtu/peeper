//! A made-up position says nothing, and a stored wall is only overruled by a clear call.

use super::*;

fn wall() -> Mount {
    Mount::OnWall {
        structure: 1,
        side: Side::Left,
    }
}

/// A site whose camera `b` stands at the placeholder the build gives an unlinked camera.
fn unlinked(x: f32, y: f32) -> SiteFile {
    let mut site = site(&[("a", 20.0, 4.0), ("b", x, y)]);
    for (view, pose) in &mut site.cameras {
        if view.camera == cam("b") {
            pose.xy.source = Source::Default;
        }
    }
    site
}

#[test]
fn fill_does_not_read_the_place_of_an_unlinked_camera() {
    let mut site = unlinked(5.0, 4.0);
    fill(
        &mut site,
        &cues(&[("a", Cues::default()), ("b", Cues::default())]),
    );
    assert_eq!(
        mounts(&site).get(&cam("a")).map(|m| &m.mount),
        Some(&Mount::Outdoor)
    );
    assert!(
        !mounts(&site).contains_key(&cam("b")),
        "inside the house means nothing here"
    );
}

#[test]
fn an_unlinked_camera_is_still_read_from_its_pictures() {
    let mut site = unlinked(5.0, 4.0);
    fill(&mut site, &cues(&[("b", sky(0.5))]));
    let b = &mounts(&site)[&cam("b")];
    assert_eq!(b.mount, Mount::Outdoor);
    assert!(
        (b.confidence - (lean::SKY_MAX / 2.0).tanh()).abs() < 1e-3,
        "{b:?}"
    );
}

#[test]
fn the_origin_camera_is_placed_even_with_a_default_source() {
    let mut site = site(&[("a", 5.0, 4.0)]);
    for pose in site.cameras.values_mut() {
        pose.xy.source = Source::Default;
    }
    fill(&mut site, &cues(&[("a", Cues::default())]));
    assert_eq!(mounts(&site)[&cam("a")].mount, Mount::Indoor);
}

#[test]
fn apply_does_not_read_the_place_of_an_unlinked_camera() {
    let mut site = unlinked(5.0, 4.0);
    apply_sketch(&mut site, &BTreeMap::new());
    assert!(!mounts(&site).contains_key(&cam("b")));
    assert!(mounts(&site).contains_key(&cam("a")));
}

/// Moves camera `b` to `(x, y)`, as an owner edit or a new placeholder does without a build.
fn move_b(site: &mut SiteFile, x: f32, y: f32, source: Source) {
    for (view, pose) in &mut site.cameras {
        if view.camera == cam("b") {
            pose.xy = at(x, y, 1.0);
            pose.xy.source = source;
        }
    }
}

#[test]
fn an_estimate_left_behind_at_a_placeholder_is_dropped() {
    let mut site = site(&[("a", 20.0, 4.0), ("b", 5.0, 4.0)]);
    fill(&mut site, &cues(&[("b", Cues::default())]));
    assert_eq!(mounts(&site)[&cam("b")].mount, Mount::Indoor);
    move_b(&mut site, 30.0, 4.0, Source::Default);
    apply_sketch(&mut site, &BTreeMap::new());
    assert!(
        !mounts(&site).contains_key(&cam("b")),
        "made inside the house, the estimate says nothing at the placeholder"
    );
}

#[test]
fn a_camera_moved_off_its_placeholder_is_read_where_it_stands() {
    let mut site = unlinked(20.0, 4.0);
    fill(&mut site, &cues(&[("b", sky(0.5))]));
    assert_eq!(mounts(&site)[&cam("b")].mount, Mount::Outdoor);
    if let Some(spatial) = site.spatial.as_mut() {
        spatial
            .mounts
            .entry(cam("b"))
            .and_modify(|m| m.height_m = est(9.0));
    }
    move_b(&mut site, 5.0, 4.0, Source::OwnerSet);
    apply_sketch(&mut site, &BTreeMap::new());
    let b = &mounts(&site)[&cam("b")];
    assert_eq!(b.mount, Mount::Indoor);
    assert_eq!(
        b.height_m.value, 2.5,
        "nothing of the stale estimate is kept"
    );
}

#[test]
fn fill_keeps_a_stored_wall_unless_the_cues_are_nearly_sure() {
    let mut site = site(&[("a", 20.0, 4.0)]);
    keep(&mut site, "a", stored(wall(), 0.7));
    fill(&mut site, &cues(&[("a", Cues::default())]));
    assert_eq!(
        mounts(&site)[&cam("a")].mount,
        wall(),
        "the position alone is not enough"
    );
    fill(&mut site, &cues(&[("a", sky(0.5))]));
    assert_eq!(mounts(&site)[&cam("a")].mount, Mount::Outdoor);
}

#[test]
fn fill_keeps_a_stored_wall_when_the_cues_say_nothing() {
    let mut site = site(&[("a", 10.1, 4.0)]);
    keep(&mut site, "a", stored(wall(), 0.7));
    fill(&mut site, &cues(&[("a", Cues::default())]));
    assert_eq!(mounts(&site)[&cam("a")].mount, wall());
}

#[test]
fn a_clear_position_settles_a_weak_stored_wall() {
    let mut site = site(&[("a", 20.0, 4.0)]);
    keep(&mut site, "a", stored(wall(), 0.3));
    apply_sketch(&mut site, &BTreeMap::new());
    let a = &mounts(&site)[&cam("a")];
    assert_eq!(a.mount, Mount::Outdoor);
    assert!(a.confidence >= ASK_BELOW, "{a:?}");
}

#[test]
fn an_unclear_position_leaves_a_weak_stored_wall() {
    let mut site = site(&[("a", 10.1, 4.0)]);
    keep(&mut site, "a", stored(wall(), 0.3));
    apply_sketch(&mut site, &BTreeMap::new());
    assert_eq!(mounts(&site)[&cam("a")].mount, wall());
}

#[test]
fn a_strong_stored_wall_is_not_overruled_by_the_position() {
    let mut site = site(&[("a", 20.0, 4.0)]);
    keep(&mut site, "a", stored(wall(), 0.8));
    apply_sketch(&mut site, &BTreeMap::new());
    assert_eq!(mounts(&site)[&cam("a")].mount, wall());
}

#[test]
fn a_stored_estimate_read_back_keeps_its_strength() {
    // An estimate written by an older build reads back as the same lean a new one would give.
    let old = stored(Mount::Indoor, 0.9);
    let g = Guess {
        mount: old.mount.clone(),
        confidence: old.confidence,
    };
    assert!(g.lean() < -2.9 && g.lean() > -3.0, "{}", g.lean());
    assert!(close(Guess::of(g.lean()).confidence, 0.9));
}
