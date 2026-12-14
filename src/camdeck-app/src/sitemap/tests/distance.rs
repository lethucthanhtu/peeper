//! "These two cameras are N metres apart": the edit it makes, and every value it refuses.

use super::*;
use crate::sitemap::edit::{DistanceRefused, MAX_POSITION_M, distance_between};

/// A built site with camera 0 at `a` and camera 1 at `b`.
fn two_at(a: [f32; 2], b: [f32; 2]) -> SiteFile {
    let mut st = state_with(2);
    let mut site = solved_site(&mut st, 2);
    for (view, pose) in &mut site.cameras {
        pose.xy.value = if view.camera == key(0) { a } else { b };
    }
    site
}

fn moved_to(site: &SiteFile, metres: f32) -> [f32; 2] {
    match distance_edit(site, &key(0), &key(1), metres) {
        Ok((_, OwnerEdit::CameraPosition(to))) => to,
        other => panic!("expected a position edit, got {other:?}"),
    }
}

#[test]
fn the_second_camera_moves_along_the_line_to_the_distance() {
    let site = two_at([1.0, 1.0], [4.0, 5.0]);
    let to = moved_to(&site, 10.0);
    assert!(
        (to[0] - 7.0).abs() < 1e-4 && (to[1] - 9.0).abs() < 1e-4,
        "{to:?}"
    );
}

#[test]
fn zero_negative_and_non_numbers_are_refused() {
    let site = two_at([0.0, 0.0], [3.0, 4.0]);
    for metres in [0.0, -0.0, -5.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert_eq!(
            distance_edit(&site, &key(0), &key(1), metres),
            Err(DistanceRefused::NotUsable),
            "{metres}"
        );
    }
}

#[test]
fn a_camera_has_no_distance_to_itself() {
    let site = two_at([0.0, 0.0], [3.0, 4.0]);
    assert_eq!(
        distance_edit(&site, &key(0), &key(0), 5.0),
        Err(DistanceRefused::NotUsable)
    );
}

#[test]
fn a_camera_not_on_the_map_is_refused() {
    let mut site = two_at([0.0, 0.0], [3.0, 4.0]);
    site.cameras.retain(|view, _| view.camera != key(1));
    assert_eq!(
        distance_edit(&site, &key(0), &key(1), 5.0),
        Err(DistanceRefused::NotOnMap)
    );
}

#[test]
fn a_distance_past_the_edge_of_the_map_is_refused_not_shortened() {
    let site = two_at([0.0, 0.0], [1.0, 0.0]);
    assert_eq!(
        distance_edit(&site, &key(0), &key(1), MAX_POSITION_M + 1.0),
        Err(DistanceRefused::TooFar)
    );
    assert_eq!(
        distance_edit(&site, &key(0), &key(1), 1.0e30),
        Err(DistanceRefused::TooFar)
    );
    // Right up to the edge still fits.
    let to = moved_to(&site, MAX_POSITION_M);
    assert!((to[0] - MAX_POSITION_M).abs() < 1e-3, "{to:?}");
}

#[test]
fn the_distance_reads_back_from_the_stored_positions() {
    let site = two_at([0.0, 0.0], [3.0, 4.0]);
    let d = distance_between(&site, &key(0), &key(1)).expect("both on the map");
    assert!((d - 5.0).abs() < 1e-4, "{d}");
    let mut gone = site;
    gone.cameras.retain(|view, _| view.camera != key(1));
    assert_eq!(distance_between(&gone, &key(0), &key(1)), None);
}

#[test]
fn a_refused_distance_leaves_the_map_as_it_was() {
    let mut st = state_with(2);
    let site = solved_site(&mut st, 2);
    run(&mut st, SitemapMsg::Solved(Box::new(site)));
    let before = st.sitemap.site.clone();
    let fx = run(
        &mut st,
        SitemapMsg::SetKnownDistance {
            a: key(0),
            b: key(1),
            metres: 500.0,
        },
    );
    assert!(fx.is_empty(), "{fx:?}");
    assert_eq!(st.sitemap.site, before);
}
