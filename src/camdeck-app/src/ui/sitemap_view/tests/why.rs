//! The card that says why "indoor or outdoor" matters: while the question is open, for a guess and
//! for a side nobody knows; after the owner's answer; and gone at any other time. Synthetic fixture only.

use std::cell::RefCell;
use std::rc::Rc;

use camdeck_sitemap::model::Mount;
use camdeck_sitemap::{View, ViewKey};
use eframe::egui::accesskit::Role;
use egui_kittest::kittest::Queryable;

use super::Rig;
use super::correct::{rig_on, rig_with, toast_up, yard_outdoor};
use super::help::side_pane;
use super::iso::{spatial_map, yard};
use super::place::scanning::STARTS;
use super::undo::wait;
use super::{effects, key, live, state_with_unlinked_map};
use crate::i18n::map::badge::{Word, t};
use crate::i18n::map::{map2d_edit, map2d_why as say};
use crate::sitemap::SitemapMsg;
use crate::state::AppState;
use crate::ui::map::view::toast::STAY_S;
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

/// The view with Yard open and its question up.
fn yard_asked() -> ViewState {
    let mut mem = yard_open();
    mem.correct.open(yard(), Mount::Indoor, None);
    mem
}

/// Checks that Yard's card gives `reason` and then what the answer changes.
fn assert_says_why(state: AppState, reason: &str) {
    let rig = rig_with(state, yard_asked());
    assert_eq!(cards(&rig), (true, false));
    assert!(rig.harness.query_by_label(reason).is_some());
    assert!(rig.harness.query_by_label(say::why_line()).is_some());
}

/// The map just after the owner answered Yard's question: "What changes" is up.
fn answered() -> Rig {
    let mut rig = rig_with(yard_outdoor(), yard_asked());
    press(&mut rig, map2d_edit::confirm());
    assert_eq!(cards(&rig), (false, true));
    rig
}

fn press(rig: &mut Rig, label: &str) {
    rig.harness
        .get_by_role_and_label(Role::Button, label)
        .click();
    rig.harness.run();
}

#[test]
fn a_guessed_side_says_why_it_matters() {
    assert_says_why(yard_outdoor(), say::from_mount(false));
}

#[test]
fn an_unknown_side_says_so_and_why_it_matters() {
    assert_says_why(spatial_map(), t(Word::WhyUnsure));
}

#[test]
fn the_owner_s_answer_says_what_it_changed() {
    let rig = answered();
    let line = say::change_line("Yard", true);
    assert!(rig.harness.query_by_label(&line).is_some());
}

/// The note about Yard is still up, and the pane shows Gate.
#[test]
fn an_answer_changes_nothing_on_another_camera_s_card() {
    let mut mem = yard_open();
    mem.correct.arm(yard(), Mount::Indoor, Mount::Unknown);
    mem.selected = Some(ViewKey {
        camera: key(0),
        view: View::Home,
    });
    let rig = rig_with(yard_outdoor(), mem);
    assert!(toast_up(&rig));
    assert_eq!(cards(&rig), (false, false));
}

#[test]
fn what_changes_goes_away_after_undo() {
    let mut rig = answered();
    press(&mut rig, map2d_edit::undo());
    assert_eq!(cards(&rig), (false, false));
}

#[test]
fn what_changes_goes_away_with_the_note() {
    let mut rig = answered();
    wait(&mut rig, STAY_S + 1.0);
    assert!(!toast_up(&rig));
    assert_eq!(cards(&rig), (false, false));
}

/// The question and the answer can no longer be given or undone, so neither card stays.
#[test]
fn both_cards_go_away_when_the_map_becomes_read_only() {
    for answer in [false, true] {
        let state = Rc::new(RefCell::new(yard_outdoor()));
        let mut rig = rig_on(&state, yard_asked());
        if answer {
            press(&mut rig, map2d_edit::confirm());
        }
        assert_eq!(cards(&rig), (!answer, answer));
        state.borrow_mut().sitemap.read_only = true;
        rig.harness.run();
        assert_eq!(cards(&rig), (false, false), "answered: {answer}");
    }
}

/// The side pane alone: the Map screen swaps it for the scan card during a scan.
#[test]
fn a_scan_takes_the_question_s_card_away() {
    for (what, start) in STARTS {
        let mut state = yard_outdoor();
        live(&mut state, 0);
        let state = Rc::new(RefCell::new(state));
        let mut rig = side_pane(&state, yard_asked());
        assert_eq!(cards(&rig), (true, false), "{what}");
        start(&mut state.borrow_mut());
        rig.harness.run();
        assert_eq!(cards(&rig), (false, false), "{what}");
    }
}

#[test]
fn neither_card_shows_while_nobody_asks() {
    let rig = rig_with(yard_outdoor(), yard_open());
    assert_eq!(cards(&rig), (false, false));
}

/// The owner answered in an earlier session: nothing changed now.
#[test]
fn an_old_answer_changes_nothing_now() {
    let mut state = yard_outdoor();
    let (camera, mount) = (yard(), Mount::Indoor);
    effects(&mut state, SitemapMsg::SetMountFact { camera, mount });
    let rig = rig_with(state, yard_open());
    assert_eq!(cards(&rig), (false, false));
}

#[test]
fn a_camera_in_the_tray_has_neither_card() {
    let rig = rig_with(state_with_unlinked_map(2), yard_open());
    rig.harness.get_by_role_and_label(Role::Heading, "Yard");
    assert_eq!(cards(&rig), (false, false));
}
