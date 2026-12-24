//! The other ways out of changing a heading by hand leave the map as it was.

use super::*;
use crate::i18n::map::map2d_place::turn as say;

const YARD_ON_MAP: &str = "Camera Yard, facing";

#[test]
fn cancel_changes_nothing_and_gives_the_focus_back() {
    let mut rig = turning();
    rig.press(Key::ArrowRight);
    let cancel = rig.harness.get_by_role_and_label(Role::Button, "Cancel");
    let at = cancel.rect().center();
    rig.click(at);
    is_over_unchanged(&mut rig);
    assert!(rig.has_focus(CHANGE));
}

#[test]
fn opening_another_camera_ends_it() {
    let mut rig = turning();
    rig.press(Key::ArrowRight);
    rig.harness.get_by_label_contains(YARD_ON_MAP).focus();
    is_over_unchanged(&mut rig);
}

#[test]
fn picking_an_area_ends_it() {
    let mut state = a_map();
    let accept = Msg::AcceptAreaSuggestion {
        name: "Front".into(),
        cameras: vec![dev(0)],
    };
    crate::state::update(&mut state, accept);
    let mut rig = turning_in(state);
    rig.press(Key::ArrowRight);
    let area = crate::i18n::map_area_a11y("Front", 1);
    rig.harness
        .get_by_role_and_label(Role::Button, &area)
        .click_accesskit();
    // Gate is in that area, so its going off the screen is not what ends this.
    is_over_unchanged(&mut rig);
}

#[test]
fn a_map_that_can_no_longer_be_saved_says_so_and_ends_it() {
    let mut rig = turning();
    rig.press(Key::ArrowRight);
    rig.state.borrow_mut().sitemap.read_only = true;
    let line = say::failed("Gate");
    let said = |rig: &Rig| rig.harness.query_by_label(&line).is_some();
    rig.harness.step();
    assert!(said(&rig));
    is_over_unchanged(&mut rig);
    rig.press(Key::Enter);
    assert_eq!(rig.edits().len(), 0);
    done::wait(&mut rig, 7.0);
    assert!(!said(&rig), "the line goes by itself");
}
