//! Tests for the pan reach of a PTZ camera (synthetic data only).

use camdeck_geo::ConfidenceLabel;
use serde_json::Value;

use super::*;
use crate::key::CameraKey;

fn cam(name: &str) -> CameraKey {
    CameraKey(name.to_string())
}

fn reach(from: f32, to: f32, share: f32, cut: bool) -> PanReach {
    PanReach::from_scan(from, to, share, cut).expect("a usable range")
}

/// A site with two cameras and a pan reach on the first.
fn site_with_reach() -> SiteFile {
    let mut site = tests_site();
    site.reach.insert(cam("a"), reach(-90.0, 90.0, 1.0, false));
    site
}

fn tests_site() -> SiteFile {
    super::tests::site()
}

#[test]
fn the_label_follows_the_share_of_placed_frames_and_a_cut_scan() {
    assert_eq!(
        reach(-90.0, 90.0, 1.0, false).label(),
        ConfidenceLabel::Good
    );
    assert_eq!(
        reach(-90.0, 90.0, 0.9, false).label(),
        ConfidenceLabel::Good
    );
    assert_eq!(
        reach(-90.0, 90.0, 1.0, true).label(),
        ConfidenceLabel::Fair,
        "a scan cut short is never good"
    );
    assert_eq!(
        reach(-90.0, 90.0, 0.6, false).label(),
        ConfidenceLabel::Fair
    );
    assert_eq!(
        reach(-90.0, 90.0, 0.59, false).label(),
        ConfidenceLabel::Rough
    );
    assert_eq!(
        reach(-90.0, 90.0, 0.0, true).label(),
        ConfidenceLabel::Rough
    );
}

#[test]
fn the_span_is_the_width_of_the_range() {
    let r = reach(-30.0, 150.0, 1.0, false);
    assert_eq!(r.span_deg(), 180.0);
    assert_eq!((r.from_deg, r.to_deg), (-30.0, 150.0));
}

#[test]
fn a_range_that_cannot_be_real_gives_no_reach() {
    for (from, to) in [
        (10.0, 10.0),
        (50.0, -50.0),
        (f32::NAN, 10.0),
        (0.0, f32::INFINITY),
        (-200.0, 200.0),
    ] {
        assert!(
            PanReach::from_scan(from, to, 1.0, false).is_none(),
            "{from} {to}"
        );
    }
    assert!(PanReach::from_scan(-90.0, 90.0, f32::NAN, false).is_none());
    assert!(PanReach::from_scan(-180.0, 180.0, 1.0, false).is_some());
}

#[test]
fn reach_roundtrips_through_the_site_file() {
    let original = site_with_reach();
    let opened = SiteFile::from_bytes(&original.to_bytes().expect("encodes")).expect("opens");
    assert_eq!(opened.file, original);
    assert_eq!(opened.file.reach[&cam("a")].label(), ConfidenceLabel::Good);
}

#[test]
fn a_file_from_before_the_sweep_still_opens_and_writes_no_empty_field() {
    let bytes = tests_site().to_bytes().expect("encodes");
    let json: Value = serde_json::from_slice(&bytes).expect("json");
    assert!(json.get("reach").is_none(), "an empty map is not written");
    let opened = SiteFile::from_bytes(&bytes).expect("an old file opens");
    assert!(opened.file.reach.is_empty());
    assert!(!opened.read_only);
}

#[test]
fn a_reach_survives_a_rebuild_while_the_camera_is_on_the_map() {
    let mut old = site_with_reach();
    old.reach
        .insert(cam("gone"), reach(-45.0, 45.0, 1.0, false));
    let rebuilt = old.rebuilt(tests_site());
    assert_eq!(
        rebuilt.reach.len(),
        1,
        "a camera that left the map loses it"
    );
    assert_eq!(rebuilt.reach[&cam("a")], old.reach[&cam("a")]);
}

#[test]
fn a_fresh_reach_wins_over_an_old_one_in_a_rebuild() {
    let old = site_with_reach();
    let mut fresh = tests_site();
    let newer = reach(-20.0, 20.0, 0.7, false);
    fresh.reach.insert(cam("a"), newer);
    assert_eq!(old.rebuilt(fresh).reach[&cam("a")], newer);
}

#[test]
fn rekey_moves_the_reach_and_keeps_the_target_one() {
    let mut site = site_with_reach();
    site.rekey(&cam("a"), &cam("z"));
    assert!(site.reach.contains_key(&cam("z")) && !site.reach.contains_key(&cam("a")));

    let mut both = site_with_reach();
    let kept = reach(-10.0, 10.0, 1.0, false);
    both.reach.insert(cam("z"), kept);
    both.rekey(&cam("a"), &cam("z"));
    assert_eq!(both.reach[&cam("z")], kept);
    assert_eq!(both.reach.len(), 1);
}

#[test]
fn a_reach_is_only_recorded_for_a_camera_on_the_map() {
    let mut site = tests_site();
    let known = reach(-60.0, 60.0, 1.0, false);
    assert!(site.set_reach(cam("a"), known));
    assert_eq!(site.reach[&cam("a")], known);
    assert!(!site.set_reach(cam("not-on-the-map"), known));
    assert_eq!(site.reach.len(), 1);
}
