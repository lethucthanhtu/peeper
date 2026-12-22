//! The owner's inside/outside answer on a 2D map, which has no spatial section (ADR-0073): it is
//! shown as the owner's own, Undo takes it back, and no other camera changes.

use eframe::egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};

use camdeck_config::areas::{Area, MapPoint, MapRect};
use camdeck_sitemap::model::Mount;

use super::correct::{facts, rig_with, toast_up};
use super::iso::label_of;
use super::{Rig, applying_rig, camera_name, dev, empty_site, key, rig, state_with_map};
use crate::i18n::map::map2d_edit as say;
use crate::sitemap::{SitemapMsg, update};
use crate::state::AppState;
use crate::ui::sitemap_view::ViewState;

const UNSURE: &str = "Inside or outside: Unsure";
const INSIDE_BY_OWNER: &str = "Inside or outside: Inside · Good · By you";

/// A 2D map of Gate and Yard.
fn flat() -> AppState {
    let state = state_with_map(2);
    let site = state.sitemap.site.as_ref().expect("a map");
    assert_eq!(site.spatial, None);
    state
}

/// Draws the house on the 2D plan and puts Yard outside it by hand: a sketch that settles Yard
/// as soon as the map makes estimates.
fn sketch_yard_outside(state: &mut AppState) {
    state.settings.areas.push(Area {
        id: "area:house".to_owned(),
        name: "House".to_owned(),
        cameras: vec![dev(1)],
        map_rect: Some(MapRect {
            x: 300.0,
            y: 200.0,
            w: 300.0,
            h: 200.0,
        }),
    });
    state
        .settings
        .map_cameras
        .insert(dev(1).as_str().to_owned(), MapPoint { x: 240.0, y: 300.0 });
}

fn answer(state: &mut AppState, n: usize, mount: Mount) {
    let camera = key(n);
    update(state, SitemapMsg::SetMountFact { camera, mount });
}

/// The tooltip of camera `n` on a map drawn from `state`.
fn tip_in(state: &AppState, n: usize) -> String {
    tip(&rig(state.clone(), empty_site()), &camera_name(state, n))
}

/// The tooltip of the camera named `name` on the map.
fn tip(rig: &Rig, name: &str) -> String {
    rig.harness
        .get_by_role_and_label(Role::Button, name)
        .accesskit_node()
        .description()
        .unwrap_or_default()
}

fn press(rig: &mut Rig, label: &str) {
    rig.harness
        .get_by_role_and_label(Role::Button, label)
        .scroll_to_me();
    rig.harness.run();
    rig.harness
        .get_by_role_and_label(Role::Button, label)
        .click();
    rig.harness.run();
}

/// The popover open on Gate with Indoors picked.
fn asking_gate(state: AppState) -> Rig {
    let mut mem = ViewState::default();
    mem.correct.open(key(0), Mount::Indoor, None);
    let mut rig = rig_with(state, mem);
    rig.harness.run();
    rig
}

#[test]
fn an_answer_for_one_camera_leaves_the_other_as_it_was() {
    let mut state = flat();
    sketch_yard_outside(&mut state);
    let before = tip_in(&state, 1);
    assert!(before.contains(UNSURE), "{before}");

    answer(&mut state, 0, Mount::Indoor);
    let gate = tip_in(&state, 0);
    assert!(gate.contains(INSIDE_BY_OWNER), "{gate}");
    assert_eq!(tip_in(&state, 1), before, "after the answer");

    answer(&mut state, 0, Mount::Unknown);
    assert_eq!(tip_in(&state, 1), before, "after taking it back");
}

#[test]
fn the_popover_answer_shows_as_the_owners_and_undo_takes_it_back() {
    let state = flat();
    let gate = camera_name(&state, 0);
    let mut rig = asking_gate(state);
    press(&mut rig, say::confirm());
    let shown = tip(&rig, &gate);
    assert!(shown.contains(INSIDE_BY_OWNER), "{shown}");

    assert!(toast_up(&rig));
    press(&mut rig, say::undo());
    let shown = tip(&rig, &gate);
    assert!(shown.contains(UNSURE), "{shown}");
    let sent = facts(&rig);
    assert_eq!(sent.len(), 2, "{sent:?}");
    assert!(sent[1].contains("Unknown"), "{sent:?}");
}

#[test]
fn undo_of_a_second_answer_returns_to_the_first() {
    let mut state = flat();
    answer(&mut state, 0, Mount::Outdoor);
    let gate = camera_name(&state, 0);
    let mut rig = asking_gate(state);
    let before = tip(&rig, &gate);
    press(&mut rig, say::confirm());
    assert!(tip(&rig, &gate).contains(INSIDE_BY_OWNER));
    press(&mut rig, say::undo());
    assert_eq!(tip(&rig, &gate), before);
    assert!(before.contains("Outside · Good · By you"), "{before}");
}

#[test]
fn the_side_pane_answer_shows_as_the_owners() {
    let state = flat();
    let gate = camera_name(&state, 0);
    let mut rig = applying_rig(state, empty_site());
    press(&mut rig, &gate);
    press(&mut rig, "Confirm Gate is inside");
    let row = label_of(&rig, "Inside or outside: Inside");
    assert_eq!(row, INSIDE_BY_OWNER);
    let shown = tip(&rig, &gate);
    assert!(shown.contains(INSIDE_BY_OWNER), "{shown}");
}
