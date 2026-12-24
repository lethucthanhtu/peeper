//! What the card of a camera in the tray offers: "Take more photos" and "Place by hand", and why
//! they may be off.

use camdeck_media::session::StateKind;
use eframe::egui;
use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};

use super::{
    Rig, dev, empty_site, is_shown, live, rig, sent, state_with_map, state_with_unlinked_map,
};
use crate::state::AppState;

const PHOTOS: &str = "Take more photos";
const BY_HAND: &str = "Place by hand";
const BY_HAND_HELP: &str = "Click the map to say where it is. You can change it later.";

/// The map with the card of Yard, a camera in the tray, open.
pub(super) fn open_yard(rig: &mut Rig) {
    rig.harness
        .get_by_role_and_label(
            Role::Button,
            "Yard: Nothing links it to the other cameras yet",
        )
        .focus();
    rig.harness.run();
    rig.harness.key_press(egui::Key::Enter);
    rig.harness.run();
    rig.harness.get_by_role_and_label(Role::Heading, "Yard");
}

fn yard(state: AppState) -> Rig {
    let mut rig = rig(state, empty_site());
    open_yard(&mut rig);
    rig.harness
        .get_by_role_and_label(Role::Button, PHOTOS)
        .scroll_to_me();
    rig.harness.run();
    rig.msgs.borrow_mut().clear();
    rig
}

/// What the view sent, without its `MapShown`.
fn asked(rig: &Rig) -> Vec<String> {
    rig.msgs.borrow_mut().retain(|m| !is_shown(m));
    sent(rig)
}

/// The button is off, says `why`, and sends nothing.
fn is_off(rig: &mut Rig, label: &str, why: &str) {
    let button = rig.harness.get_by_role_and_label(Role::Button, label);
    assert!(button.accesskit_node().is_disabled(), "{label}");
    assert_eq!(
        button.accesskit_node().description().as_deref(),
        Some(why),
        "{label}"
    );
    button.click();
    rig.harness.run();
    assert_eq!(asked(rig), [""; 0]);
}

/// Both buttons work, on one line.
fn both_stand_side_by_side(rig: &Rig) {
    let at = |label| {
        let button = rig.harness.get_by_role_and_label(Role::Button, label);
        assert!(!button.accesskit_node().is_disabled(), "{label}");
        assert!(button.rect().height() >= 32.0, "{label}");
        button.rect()
    };
    let (photos, by_hand) = (at(PHOTOS), at(BY_HAND));
    assert!(photos.right() <= by_hand.left());
    assert_eq!(photos.y_range(), by_hand.y_range());
}

#[test]
fn a_camera_in_the_tray_offers_new_photos_and_placing_by_hand() {
    let mut state = state_with_unlinked_map(2);
    live(&mut state, 0);
    let rig = yard(state);
    for (label, help) in [
        (
            PHOTOS,
            "Takes new pictures from every camera, then redraws the map. Taking them moves \
             no camera. About 2 minutes.",
        ),
        (BY_HAND, BY_HAND_HELP),
    ] {
        let button = rig.harness.get_by_role_and_label(Role::Button, label);
        let node = button.accesskit_node();
        assert_eq!(node.description().as_deref(), Some(help), "{label}");
    }
    both_stand_side_by_side(&rig);
}

#[test]
fn a_camera_the_map_is_unsure_of_offers_both_and_they_work() {
    // A map of unknown scale: the reach of every camera is a rough guess.
    let mut state = state_with_map(2);
    live(&mut state, 0);
    let mut rig = rig(state, empty_site());
    rig.harness.get_by_role_and_label(Role::Heading, "Gate");
    both_stand_side_by_side(&rig);
    rig.harness
        .get_by_role_and_label(Role::Button, BY_HAND)
        .scroll_to_me();
    rig.harness.run();
    rig.msgs.borrow_mut().clear();
    rig.harness
        .get_by_role_and_label(Role::Button, PHOTOS)
        .click();
    rig.harness.run();
    assert_eq!(asked(&rig), ["Sitemap(StartBuild)"]);
    rig.harness
        .get_by_role_and_label(Role::Button, BY_HAND)
        .click();
    rig.harness.run();
    rig.harness
        .get_by_label_contains("Click the map where Gate is.");
}

#[test]
fn a_camera_the_map_is_sure_of_does_not() {
    let mut state = state_with_map(2);
    let site = state.sitemap.site.as_mut().expect("a map");
    site.scale.value = 1.0;
    site.scale.cov = 0.0001;
    for pose in site.cameras.values_mut() {
        pose.height_m.cov = 0.01;
        pose.yaw_deg.cov = 1.0;
        pose.hfov_deg.cov = 1.0;
    }
    let rig = rig(state, empty_site());
    rig.harness.get_by_role_and_label(Role::Heading, "Gate");
    for label in [PHOTOS, BY_HAND] {
        assert!(rig.harness.query_by_label(label).is_none(), "{label}");
    }
}

#[test]
fn take_more_photos_asks_for_exactly_one_build() {
    let mut state = state_with_unlinked_map(2);
    live(&mut state, 0);
    let mut rig = yard(state);
    rig.harness
        .get_by_role_and_label(Role::Button, PHOTOS)
        .click();
    rig.harness.run();
    assert_eq!(asked(&rig), ["Sitemap(StartBuild)"]);
}

#[test]
fn the_keyboard_reaches_both_buttons_in_order() {
    let mut state = state_with_unlinked_map(2);
    live(&mut state, 0);
    let mut rig = yard(state);
    let photos = rig.harness.get_by_role_and_label(Role::Button, PHOTOS);
    photos.focus();
    rig.harness.run();
    rig.harness.key_press(egui::Key::Tab);
    rig.harness.run();
    let by_hand = rig.harness.get_by_role_and_label(Role::Button, BY_HAND);
    assert!(by_hand.is_focused());
}

#[test]
fn a_read_only_map_turns_both_off_and_says_why() {
    let mut state = state_with_unlinked_map(2);
    live(&mut state, 0);
    state.sitemap.read_only = true;
    let mut rig = yard(state);
    for label in [PHOTOS, BY_HAND] {
        is_off(&mut rig, label, "The map is read-only.");
    }
}

#[test]
fn no_new_photos_while_every_camera_is_offline() {
    let mut state = state_with_unlinked_map(2);
    for n in 0..2 {
        live(&mut state, n);
        let tile = state.tiles.get_mut(&dev(n)).expect("a tile");
        tile.state = StateKind::DeviceOffline;
    }
    let mut rig = yard(state);
    is_off(&mut rig, PHOTOS, "No camera is sending pictures.");
    let by_hand = rig.harness.get_by_role_and_label(Role::Button, BY_HAND);
    assert!(!by_hand.accesskit_node().is_disabled());
}
