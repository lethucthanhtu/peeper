//! The card that says why "indoor or outdoor" matters: for a guess, for a side nobody knows, after
//! the owner's answer, and gone for a camera that is not on the map. Synthetic fixture only.

use camdeck_sitemap::model::Mount;
use camdeck_sitemap::{View, ViewKey};
use eframe::egui::accesskit::Role;
use egui_kittest::kittest::Queryable;

use super::Rig;
use super::correct::{rig_with, yard_outdoor};
use super::iso::{spatial_map, yard};
use super::state_with_unlinked_map;
use crate::i18n::map::badge::{Word, t};
use crate::i18n::map::{map2d_edit, map2d_why as say};
use crate::state::AppState;
use crate::ui::sitemap_view::ViewState;

/// The view with Yard open in the side pane.
fn yard_open() -> ViewState {
    ViewState {
        selected: Some(ViewKey {
            camera: yard(),
            view: View::Home,
        }),
        ..ViewState::default()
    }
}

/// Which of the two cards is up: why, what changed.
fn cards(rig: &Rig) -> (bool, bool) {
    let up = |title| {
        let found = rig.harness.query_by_role_and_label(Role::Heading, title);
        found.is_some()
    };
    (up(say::why_title()), up(say::change_title()))
}

/// Checks that Yard's card gives `reason` and then what the answer changes.
fn assert_says_why(state: AppState, reason: Word) {
    let rig = rig_with(state, yard_open());
    assert_eq!(cards(&rig), (true, false));
    assert!(rig.harness.query_by_label(t(reason)).is_some());
    assert!(rig.harness.query_by_label(say::why_line()).is_some());
}

#[test]
fn a_guessed_side_says_why_it_matters() {
    assert_says_why(yard_outdoor(), Word::WhyAutoPlace);
}

#[test]
fn an_unknown_side_says_so_and_why_it_matters() {
    assert_says_why(spatial_map(), Word::WhyUnsure);
}

#[test]
fn the_owner_s_answer_says_what_it_changed() {
    let mut mem = yard_open();
    mem.correct.open(yard(), Mount::Indoor, None);
    let mut rig = rig_with(yard_outdoor(), mem);
    rig.harness
        .get_by_role_and_label(Role::Button, map2d_edit::confirm())
        .click();
    rig.harness.run();
    assert_eq!(cards(&rig), (false, true));
    let line = say::change_line("Yard", true);
    assert!(rig.harness.query_by_label(&line).is_some());
}

#[test]
fn a_camera_in_the_tray_has_neither_card() {
    let rig = rig_with(state_with_unlinked_map(2), yard_open());
    rig.harness.get_by_role_and_label(Role::Heading, "Yard");
    assert_eq!(cards(&rig), (false, false));
}
