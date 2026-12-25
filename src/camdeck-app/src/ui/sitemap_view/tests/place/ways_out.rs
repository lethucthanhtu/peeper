//! Every way out of placing by hand leaves the map as it was.

use super::super::{dev, effects};
use super::*;
use crate::i18n::map::map2d;
use crate::state::Dialog;

#[test]
fn escape_ends_placing_and_a_second_escape_closes_the_map() {
    let mut rig = Rig::placing();
    rig.press(Key::Escape);
    rig.is_over_with_the_map_unchanged();
    assert_eq!(rig.closes(), 0, "the Map stays open");
    assert!(rig.has_focus(BY_HAND));
    rig.press(Key::Escape);
    assert_eq!(rig.closes(), 1);
}

#[test]
fn escape_in_an_open_dialog_leaves_placing_on() {
    let mut rig = Rig::placing();
    rig.state.borrow_mut().dialogs.open = Some(Dialog::About);
    rig.press(Key::Escape);
    assert!(rig.is_placing(), "Escape is the dialog's");
    rig.state.borrow_mut().dialogs.open = None;
    rig.press(Key::Escape);
    rig.is_over_with_the_map_unchanged();
}

#[test]
fn cancel_ends_placing() {
    let mut rig = Rig::placing();
    let cancel = rig.harness.get_by_role_and_label(Role::Button, "Cancel");
    let at = cancel.rect().center();
    rig.click(at);
    rig.is_over_with_the_map_unchanged();
    assert!(rig.has_focus(BY_HAND));
}

#[test]
fn opening_another_camera_ends_placing() {
    let mut rig = Rig::placing();
    rig.enter(SHED);
    rig.is_over_with_the_map_unchanged();
}

#[test]
fn hiding_the_map_ends_placing() {
    let mut rig = Rig::placing();
    rig.shown.set(false);
    rig.harness.run();
    rig.harness.run();
    // Escape is the Map's again from the first frame that draws it.
    rig.shown.set(true);
    rig.harness.key_press(Key::Escape);
    rig.harness.step();
    assert_eq!(rig.closes(), 1);
    rig.is_over_with_the_map_unchanged();
}

#[test]
fn picking_an_area_ends_placing() {
    let mut state = state_with_unlinked_map(3);
    let accept = Msg::AcceptAreaSuggestion {
        name: "Front".into(),
        cameras: vec![dev(0)],
    };
    crate::state::update(&mut state, accept);
    let mut rig = Rig::placing_in(state);
    rig.harness
        .get_by_role_and_label(Role::Button, &i18n::map_area_a11y("Front", 1))
        .click_accesskit();
    rig.is_over_with_the_map_unchanged();
}

#[test]
fn a_build_ends_placing_for_good() {
    let mut rig = Rig::placing();
    let middle = rig.ghost();
    effects(&mut rig.state.borrow_mut(), SitemapMsg::StartBuild);
    rig.is_over_with_the_map_unchanged();
    effects(&mut rig.state.borrow_mut(), SitemapMsg::CancelBuild);
    rig.is_over_with_the_map_unchanged();
    // The map is back, and neither a click nor Enter still places the camera.
    rig.harness.get_by_role_and_label(Role::Button, YARD);
    rig.click(middle + Vec2::new(60.0, 45.0));
    rig.press(Key::Enter);
    rig.is_over_with_the_map_unchanged();
}

#[test]
fn escape_closes_the_map_during_a_build_that_ended_placing() {
    let mut rig = Rig::placing();
    effects(&mut rig.state.borrow_mut(), SitemapMsg::StartBuild);
    rig.harness.run();
    rig.press(Key::Escape);
    assert_eq!(rig.closes(), 1);
}

#[test]
fn escape_closes_the_map_during_a_build_that_hid_the_forget_question() {
    let mut state = state_with_unlinked_map(3);
    state.settings.detection.story_tracking = true;
    let mut rig = Rig::new(state);
    rig.enter(map2d::forget());
    rig.harness.get_by_label(map2d::forget_ask());
    effects(&mut rig.state.borrow_mut(), SitemapMsg::StartBuild);
    rig.harness.run();
    rig.press(Key::Escape);
    assert_eq!(rig.closes(), 1);
}

#[test]
fn escape_right_after_placing_still_answers_an_open_forget_question() {
    let mut state = state_with_unlinked_map(3);
    state.settings.detection.story_tracking = true;
    let mut rig = Rig::placing_in(state);
    let middle = rig.ghost();
    rig.enter(map2d::forget());
    rig.harness.get_by_label(map2d::forget_ask());
    assert!(rig.is_placing());
    rig.point(middle);
    for pressed in [true, false] {
        rig.harness.event(egui::Event::PointerButton {
            pos: middle,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
        rig.harness.step();
    }
    rig.placed_at();
    // The very next frame.
    rig.harness.key_press(Key::Escape);
    rig.harness.step();
    rig.harness.run();
    assert_eq!(rig.closes(), 0);
    assert!(rig.harness.query_by_label(map2d::forget_ask()).is_none());
}

#[test]
fn a_sweep_ends_placing_and_leaves_escape_to_the_map() {
    let mut rig = Rig::placing();
    crate::ui::sitemap_view::shots::sweep::start(&mut rig.state.borrow_mut(), dev(0));
    rig.harness.step();
    assert!(!rig.is_placing());
    rig.harness.key_press(Key::Escape);
    rig.harness.step();
    assert_eq!(rig.closes(), 1);
    assert!(rig.edits().is_empty());
}

/// Lets the line about the failure run out.
fn failure_passes(rig: &mut Rig) {
    rig.harness.get_by_role_and_label(Role::Status, FAILED);
    assert!(rig.harness.query_by_label(GHOST).is_none());
    // One frame is a quarter of a second in the harness.
    for _ in 0..30 {
        rig.harness.step();
    }
    assert!(rig.harness.query_by_label(FAILED).is_none());
    rig.is_over_with_the_map_unchanged();
}

#[test]
fn a_camera_that_left_the_map_says_so_and_ends_placing() {
    let mut rig = Rig::placing();
    if let Some(site) = rig.state.borrow_mut().sitemap.site.as_mut() {
        site.cameras.retain(|v, _| v.camera != key(1));
    }
    rig.harness.step();
    failure_passes(&mut rig);
}

#[test]
fn a_map_that_became_read_only_says_so_and_ends_placing() {
    let mut rig = Rig::placing();
    rig.state.borrow_mut().sitemap.read_only = true;
    rig.harness.step();
    failure_passes(&mut rig);
}
