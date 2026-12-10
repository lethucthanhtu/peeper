//! Areas on the built map: zones around placed cameras and suggestions from camera positions.

use camdeck_config::areas::SuggestionReason;
use camdeck_geo::Source;

use super::*;
use crate::sitemap::zones::{NEAR, ZONE_PAD, suggestions, zones};

/// A built site with `n` cameras, each moved to the given position as if the build linked it.
fn site_at(st: &mut AppState, at: &[[f32; 2]]) -> SiteFile {
    let n = u8::try_from(at.len()).expect("few cameras");
    let mut site = solved_site(st, n);
    for (i, xy) in (0u8..).zip(at) {
        let pose = site
            .cameras
            .iter_mut()
            .find(|(view, _)| view.camera == key(i))
            .map(|(_, pose)| pose)
            .expect("camera on the map");
        pose.xy.value = *xy;
        pose.xy.source = Source::OwnerSet;
    }
    site
}

fn make_area(st: &mut AppState, name: &str, cams: &[u8]) {
    crate::state::update(
        st,
        Msg::AcceptAreaSuggestion {
            name: name.into(),
            cameras: cams.iter().map(|&n| dev(n)).collect(),
        },
    );
}

fn near(name: &str) -> String {
    format!("Near {name}")
}

#[test]
fn a_zone_is_the_padded_box_around_its_cameras() {
    let mut st = state_with(3);
    let site = site_at(&mut st, &[[0.0, 0.0], [10.0, 4.0], [50.0, 50.0]]);
    make_area(&mut st, "Yard", &[0, 1]);
    let (drawn, unplaced) = zones(&st, &site);
    assert!(unplaced.is_empty());
    assert_eq!(drawn.len(), 1);
    assert_eq!(drawn[0].name, "Yard");
    assert_eq!(drawn[0].placed, 2);
    assert_eq!(drawn[0].min, [-ZONE_PAD, -ZONE_PAD]);
    assert_eq!(drawn[0].max, [10.0 + ZONE_PAD, 4.0 + ZONE_PAD]);
}

#[test]
fn an_area_without_placed_cameras_is_listed_not_drawn() {
    let mut st = state_with(3);
    let mut site = site_at(&mut st, &[[0.0, 0.0], [1.0, 1.0], [2.0, 2.0]]);
    site.cameras.retain(|view, _| view.camera != key(2));
    make_area(&mut st, "Shed", &[2]);
    let (drawn, unplaced) = zones(&st, &site);
    assert!(drawn.is_empty());
    assert_eq!(unplaced, vec!["Shed".to_owned()]);
}

#[test]
fn close_unassigned_cameras_are_suggested_together() {
    let mut st = state_with(4);
    let far = NEAR * 10.0;
    let site = site_at(
        &mut st,
        &[[0.0, 0.0], [NEAR / 2.0, 0.0], [NEAR, 0.0], [far, far]],
    );
    let found = suggestions(&st, &site, near);
    // 0-1 and 1-2 are close, so 0, 1 and 2 chain into one group; 3 is alone.
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].name, "Near Camera 0");
    assert_eq!(found[0].cameras, vec![dev(0), dev(1), dev(2)]);
    assert_eq!(found[0].reason, SuggestionReason::NearOnMap);
}

#[test]
fn cameras_already_in_an_area_are_never_suggested() {
    let mut st = state_with(3);
    let site = site_at(&mut st, &[[0.0, 0.0], [1.0, 0.0], [2.0, 0.0]]);
    make_area(&mut st, "Porch", &[0, 1]);
    assert!(suggestions(&st, &site, near).is_empty());
}

fn rename(st: &mut AppState, n: u8, name: &str) {
    let cam = st.cameras.iter_mut().find(|c| c.id == dev(n));
    cam.expect("camera in the state").name = name.to_owned();
}

#[test]
fn a_suggestion_whose_name_is_taken_gets_a_number() {
    let mut st = state_with(3);
    let site = site_at(&mut st, &[[0.0, 0.0], [1.0, 0.0], [90.0, 90.0]]);
    make_area(&mut st, "Near Camera 0", &[2]);
    let found = suggestions(&st, &site, near);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].name, "Near Camera 0 2");
}

#[test]
fn two_groups_led_by_the_same_name_are_both_suggested() {
    let mut st = state_with(4);
    let far = NEAR * 10.0;
    let site = site_at(
        &mut st,
        &[[0.0, 0.0], [1.0, 0.0], [far, far], [far + 1.0, far]],
    );
    rename(&mut st, 0, "Gate");
    rename(&mut st, 2, "Gate");
    let names: Vec<String> = suggestions(&st, &site, near)
        .into_iter()
        .map(|s| s.name)
        .collect();
    assert_eq!(
        names,
        vec!["Near Gate".to_owned(), "Near Gate 2".to_owned()]
    );
}

#[test]
fn a_camera_without_a_name_never_gives_an_empty_suggestion_name() {
    let mut st = state_with(4);
    let far = NEAR * 10.0;
    let site = site_at(
        &mut st,
        &[[0.0, 0.0], [1.0, 0.0], [far, far], [far + 1.0, far]],
    );
    rename(&mut st, 0, "");
    rename(&mut st, 2, "  ");
    let found = suggestions(&st, &site, near);
    assert_eq!(found.len(), 2, "both groups are suggested");
    for s in &found {
        assert!(s.name.trim() != "Near", "{:?}", s.name);
    }
    assert_ne!(found[0].name, found[1].name);
}

#[test]
fn suggestions_differing_only_in_case_or_spacing_get_a_number() {
    let mut st = state_with(4);
    let far = NEAR * 10.0;
    let site = site_at(
        &mut st,
        &[[0.0, 0.0], [1.0, 0.0], [far, far], [far + 1.0, far]],
    );
    rename(&mut st, 0, "Big  gate");
    rename(&mut st, 2, "Big Gate");
    let names: Vec<String> = suggestions(&st, &site, near)
        .into_iter()
        .map(|s| s.name)
        .collect();
    assert_eq!(
        names,
        vec!["Near Big gate".to_owned(), "Near Big Gate 2".to_owned()]
    );
}

#[test]
fn a_name_past_the_length_limit_still_gets_a_free_numbered_name() {
    use camdeck_config::areas::{MAX_AREA_NAME_CHARS, clean_area_name};
    // Before the fix every numbered candidate cleaned back to the taken name and the search never
    // ended, so run it on a thread and give up after a few seconds.
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let long = "x".repeat(MAX_AREA_NAME_CHARS + 10);
        let mut st = state_with(3);
        let site = site_at(&mut st, &[[0.0, 0.0], [1.0, 0.0], [90.0, 90.0]]);
        rename(&mut st, 0, &long);
        make_area(&mut st, &near(&long), &[2]);
        let taken = st.areas()[0].name.clone();
        let names: Vec<String> = suggestions(&st, &site, near)
            .into_iter()
            .map(|s| s.name)
            .collect();
        let _ = tx.send((taken, names));
    });
    let (taken, names) = rx
        .recv_timeout(std::time::Duration::from_secs(10))
        .expect("the suggestion name search ends");
    assert_eq!(names.len(), 1, "{names:?}");
    let name = &names[0];
    assert_eq!(clean_area_name(name).as_deref(), Some(name.as_str()));
    assert!(name.chars().count() <= MAX_AREA_NAME_CHARS, "{name}");
    assert!(name.ends_with(" 2"), "{name}");
    assert_ne!(name.to_lowercase(), taken.to_lowercase());
}

#[test]
fn accepting_a_suggestion_draws_its_zone() {
    let mut st = state_with(2);
    let site = site_at(&mut st, &[[0.0, 0.0], [3.0, 0.0]]);
    let found = suggestions(&st, &site, near);
    assert_eq!(found.len(), 1);
    make_area(
        &mut st,
        &found[0].name,
        &[0, 1], // the suggestion's cameras
    );
    assert!(suggestions(&st, &site, near).is_empty());
    assert_eq!(zones(&st, &site).0.len(), 1);
}

#[test]
fn unlinked_cameras_in_the_placeholder_row_are_not_suggested() {
    let mut st = state_with(3);
    let mut site = site_at(&mut st, &[[0.0, 0.0], [90.0, 90.0], [91.0, 90.0]]);
    // Cameras 1 and 2 were never linked: the build put them in its row, close by accident.
    for (view, pose) in &mut site.cameras {
        if view.camera != key(0) {
            pose.xy.source = Source::Default;
        }
    }
    assert!(suggestions(&st, &site, near).is_empty());
}
