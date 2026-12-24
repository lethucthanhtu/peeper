//! The badge of a camera's position (ADR-0078 S1, M2D-04): Good only for the owner's word, Fair
//! for the app's own place or the camera the map is measured from, a loose place in the tray;
//! one tap confirms it, and the owner's place stays after a rebuild.

use eframe::egui;
use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};

use camdeck_geo::Source;
use camdeck_sitemap::model::OwnerEdit;
use camdeck_sitemap::{View, ViewKey};

use super::{Rig, camera_name, effects, empty_site, key, rig, sent, solved, state_with_map};
use crate::sitemap::SitemapMsg;
use crate::state::AppState;

fn yard() -> ViewKey {
    ViewKey {
        camera: key(1),
        view: View::Home,
    }
}

/// The rig with camera `n` picked on the map.
fn picked(state: AppState, n: usize) -> Rig {
    let name = camera_name(&state, n);
    let mut rig = rig(state, empty_site());
    rig.harness
        .get_by_role_and_label(Role::Button, &name)
        .click();
    rig.harness.run();
    rig
}

/// Why the fact named `row` is as sure as it is, as a screen reader hears it.
fn described(rig: &Rig, row: &str) -> String {
    let node = rig.harness.get_by_label(row);
    let why = node.accesskit_node().data().description();
    why.unwrap_or_default().to_owned()
}

#[test]
fn the_camera_the_map_is_measured_from_is_fair_by_default() {
    let rig = picked(state_with_map(2), 0);
    rig.harness.get_by_label("Position: Fair · Default");
    let why = described(&rig, "Position: Fair · Default");
    assert_eq!(why, "The map is measured from this camera.");
}

#[test]
fn a_place_the_app_found_is_fair_never_good() {
    let rig = picked(state_with_map(2), 1);
    rig.harness.get_by_label("Position: Fair · Auto");
    let why = described(&rig, "Position: Fair · Auto");
    assert!(
        why.contains("Placed by the app from what the cameras saw"),
        "{why}"
    );
    assert!(
        rig.harness
            .query_by_label_contains("Position: Good")
            .is_none(),
        "no Good without evidence"
    );
}

#[test]
fn the_owner_s_place_is_good_and_needs_no_confirm() {
    let mut state = state_with_map(2);
    effects(
        &mut state,
        SitemapMsg::Edit(yard(), OwnerEdit::CameraPosition([4.0, 3.0])),
    );
    let rig = picked(state, 1);
    rig.harness.get_by_label("Position: 100% · Owner");
    assert!(
        rig.harness
            .query_by_label("Confirm position of Yard")
            .is_none()
    );
    rig.harness
        .get_by_role_and_label(Role::Button, "Move Yard on the map");
}

/// The full names of the drawn camera markers, as the buttons and as the hidden list say them.
fn spoken(rig: &Rig, role: Role) -> Vec<String> {
    let nodes = rig.harness.query_all_by_role(role);
    let said = nodes.filter_map(|node| {
        let node = node.accesskit_node();
        match role {
            Role::ListItem => node.data().description().map(str::to_owned),
            _ => node.label(),
        }
    });
    said.filter(|text| text.contains("Position: ")).collect()
}

#[test]
fn a_drawn_marker_says_100_percent_for_the_owner_s_place_only() {
    let mut state = state_with_map(2);
    effects(
        &mut state,
        SitemapMsg::Edit(yard(), OwnerEdit::CameraPosition([4.0, 3.0])),
    );
    let rig = rig(state, empty_site());
    // Nothing is picked, so the side pane has no "Position" row: these are the markers.
    for role in [Role::Button, Role::ListItem] {
        let said = spoken(&rig, role);
        assert_eq!(said.len(), 2, "{role:?}: {said:?}");
        let of = |name: &str| said.iter().find(|text| text.contains(name)).unwrap();
        assert!(of("Yard").ends_with("Position: 100%"), "{role:?}: {said:?}");
        assert!(of("Gate").ends_with("Position: Fair"), "{role:?}: {said:?}");
    }
}

#[test]
fn the_owner_s_place_stays_good_after_a_rebuild() {
    let mut state = state_with_map(2);
    effects(
        &mut state,
        SitemapMsg::Edit(yard(), OwnerEdit::CameraPosition([4.0, 3.0])),
    );
    let site = solved(&mut state, 2);
    effects(&mut state, SitemapMsg::Solved(Box::new(site)));
    let Some(pose) = state.sitemap.site.as_ref().map(|s| &s.cameras[&yard()]) else {
        panic!("a rebuilt map");
    };
    assert_eq!(pose.xy.source, Source::OwnerSet);
    assert_eq!(pose.xy.value, [4.0, 3.0]);
    let rig = picked(state, 1);
    rig.harness.get_by_label("Position: 100% · Owner");
}

#[test]
fn confirm_keeps_the_app_s_place_as_the_owner_s() {
    let mut rig = picked(state_with_map(2), 1);
    rig.harness
        .get_by_role_and_label(Role::Button, "Confirm position of Yard")
        .click();
    rig.harness.run();
    let sent = sent(&rig);
    assert!(
        sent.iter()
            .any(|m| m.contains("CameraPosition") && m.contains("CameraKey(\"synthetic-cam-1\")")),
        "{sent:?}"
    );
}

#[test]
fn change_sends_nothing_until_the_camera_is_moved() {
    let mut rig = picked(state_with_map(2), 1);
    rig.harness
        .get_by_role_and_label(Role::Button, "Move Yard on the map")
        .click();
    rig.harness.run();
    let sent = sent(&rig);
    assert!(!sent.iter().any(|m| m.contains("Edit(")), "{sent:?}");
}

#[test]
fn a_loose_place_has_no_badge_on_the_map() {
    // Sure only to within several metres: Low, so the camera waits in the tray, not on the map.
    let mut state = state_with_map(2);
    if let Some(pose) = state
        .sitemap
        .site
        .as_mut()
        .and_then(|site| site.cameras.get_mut(&yard()))
    {
        pose.xy.cov = [[9.0, 0.0], [0.0, 9.0]];
    }
    let name = camera_name(&state, 1);
    let rig = rig(state, empty_site());
    assert!(rig.harness.query_by_label(&name).is_none());
    rig.harness
        .get_by_label_contains("Yard: Too unsure where it is (±");
}
