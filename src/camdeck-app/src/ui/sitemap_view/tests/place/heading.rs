//! "Change" on the heading row, on the whole Map screen: one click or Enter saves the way the arrow
//! points, it can be undone, and no camera is ever told to turn.

use camdeck_geo::Source;

use super::super::{dev, effects, state_with_map};
use super::*;
use crate::state::Effect;

mod done;
mod ways_out;

const CHANGE: &str = "Change heading of Gate";
const ARROW: &str = "Heading of Gate on the map";
const HINT: &str = "Click the map where Gate looks.";
const ELSEWHERE: &str = "not where it looks now";
const UNDO: &str = "Undo";

/// The heading the map starts with, degrees.
const FROM: f32 = 40.0;

fn a_map() -> AppState {
    let mut state = state_with_map(2);
    live(&mut state, 0);
    let site = state.sitemap.site.as_mut().expect("a map");
    for (view, pose) in &mut site.cameras {
        if view.camera == key(0) {
            pose.yaw_deg.value = FROM;
        }
    }
    state
}

/// The Map with the arrow of Gate's heading up, started from the keyboard.
fn turning() -> Rig {
    turning_in(a_map())
}

fn turning_in(state: AppState) -> Rig {
    let mut rig = Rig::new(state);
    rig.enter(CHANGE);
    assert!(is_turning(&rig));
    rig.msgs.borrow_mut().clear();
    rig
}

fn is_turning(rig: &Rig) -> bool {
    rig.harness.query_by_label_contains(HINT).is_some()
}

/// The one heading that was sent for Gate.
fn saved(rig: &Rig) -> f32 {
    match &rig.edits()[..] {
        [(view, OwnerEdit::CameraYaw(deg))] if view.camera == key(0) => *deg,
        other => panic!("not one heading of Gate: {other:?}"),
    }
}

/// The heading the map holds, and whose it is.
fn held(rig: &Rig) -> (f32, Source) {
    let state = rig.state.borrow();
    let site = state.sitemap.site.as_ref().expect("a map");
    let mut poses = site.cameras.iter();
    let (_, pose) = poses.find(|(v, _)| v.camera == key(0)).expect("Gate");
    (pose.yaw_deg.value, pose.yaw_deg.source)
}

/// The arrow is gone and the map is as it was.
fn is_over_unchanged(rig: &mut Rig) {
    rig.harness.run();
    assert!(!is_turning(rig));
    assert!(rig.harness.query_by_label(ARROW).is_none());
    assert_eq!(rig.edits().len(), 0);
}

/// Where the arrow points from and the tip of it.
fn tip(rig: &Rig) -> Pos2 {
    let arrow = rig.harness.get_by_role_and_label(Role::Button, ARROW);
    arrow.rect().center()
}

fn camera(rig: &Rig) -> Pos2 {
    crate::ui::sitemap_view::bearing::tip(tip(rig), FROM + 180.0, 72.0)
}

#[test]
fn a_click_saves_the_way_from_the_camera_to_it() {
    let mut rig = turning();
    let at = camera(&rig);
    rig.click(at + Vec2::new(50.0, 0.0));
    assert!((saved(&rig) - 90.0).abs() <= 1.0, "{}", saved(&rig));
    assert_eq!(held(&rig).1, Source::OwnerSet);
    assert!(!is_turning(&rig));
}

#[test]
fn a_click_on_the_camera_itself_gives_no_direction() {
    let mut rig = turning();
    let at = camera(&rig);
    rig.click(at + Vec2::new(2.0, 2.0));
    assert_eq!(rig.edits().len(), 0);
    assert!(is_turning(&rig));
}

#[test]
fn the_arrow_keys_turn_it_and_only_enter_saves() {
    let mut rig = turning();
    assert!(rig.has_focus(ARROW));
    rig.press(Key::ArrowRight);
    rig.harness
        .key_press_modifiers(Modifiers::SHIFT, Key::ArrowRight);
    rig.harness.run();
    rig.press(Key::ArrowLeft);
    assert_eq!(rig.edits().len(), 0, "turning the arrow sends nothing");
    rig.press(Key::Enter);
    assert!((saved(&rig) - (FROM + 20.0)).abs() < 0.01);
}

#[test]
fn a_screen_reader_hears_the_keys_and_the_direction() {
    let mut rig = turning();
    let arrow = rig.harness.get_by_role_and_label(Role::Button, ARROW);
    let help = arrow.accesskit_node().description().expect("its keys");
    assert!(help.contains("5 degrees"), "{help}");
    let spoken = |rig: &Rig, words: &str| {
        let mut all = rig.harness.query_all_by_role(Role::Status);
        all.any(|n| {
            n.accesskit_node()
                .label()
                .is_some_and(|l| l.contains(words))
        })
    };
    rig.press(Key::ArrowRight);
    assert!(spoken(&rig, "45 degrees"));
}

#[test]
fn a_held_enter_saves_nothing() {
    let mut rig = Rig::new(a_map());
    rig.harness
        .get_by_role_and_label(Role::Button, CHANGE)
        .focus();
    rig.harness.run();
    // Without a release in between, every further press is a repeat.
    for _ in 0..3 {
        rig.harness.key_down(Key::Enter);
        rig.harness.run();
    }
    assert!(is_turning(&rig));
    assert_eq!(rig.edits().len(), 0);
    rig.harness.key_up(Key::Enter);
    rig.press(Key::Enter);
    saved(&rig);
}

#[test]
fn escape_changes_nothing_and_gives_the_focus_back() {
    let mut rig = turning();
    rig.press(Key::ArrowRight);
    rig.press(Key::Escape);
    is_over_unchanged(&mut rig);
    assert_eq!(rig.closes(), 0);
    assert!(rig.has_focus(CHANGE));
}

#[test]
fn a_build_ends_it() {
    let mut rig = turning();
    effects(&mut rig.state.borrow_mut(), SitemapMsg::StartBuild);
    is_over_unchanged(&mut rig);
    effects(&mut rig.state.borrow_mut(), SitemapMsg::CancelBuild);
    is_over_unchanged(&mut rig);
    rig.press(Key::Enter);
    assert!(rig.edits().is_empty());
}

#[test]
fn a_sweep_ends_it_and_leaves_escape_to_the_map() {
    let mut rig = turning();
    crate::ui::sitemap_view::shots::sweep::start(&mut rig.state.borrow_mut(), dev(0));
    rig.harness.run();
    assert!(!is_turning(&rig));
    rig.press(Key::Escape);
    assert_eq!(rig.closes(), 1);
    assert!(rig.edits().is_empty());
}

#[test]
fn another_screen_ends_it() {
    let mut rig = turning();
    rig.shown.set(false);
    rig.harness.run();
    rig.harness.run();
    rig.shown.set(true);
    is_over_unchanged(&mut rig);
}

#[test]
fn a_camera_taken_off_the_map_ends_it() {
    let mut rig = turning();
    if let Some(site) = rig.state.borrow_mut().sitemap.site.as_mut() {
        site.cameras.retain(|view, _| view.camera != key(0));
    }
    is_over_unchanged(&mut rig);
}

#[test]
fn a_camera_that_looks_elsewhere_now_keeps_the_heading_of_its_saved_position() {
    let mut state = a_map();
    // It reported a quarter of its range, 45 degrees clockwise.
    effects(&mut state, SitemapMsg::Panned(dev(0), 0.0));
    effects(&mut state, SitemapMsg::Panned(dev(0), 0.25));
    let mut rig = turning_in(state);
    rig.harness.get_by_label_contains(ELSEWHERE);
    rig.press(Key::Enter);
    assert!((saved(&rig) - FROM).abs() < 0.01, "not the live heading");
}

#[test]
fn undo_brings_the_guess_back_by_the_button_or_ctrl_z() {
    for by_key in [false, true] {
        let mut rig = turning();
        let before = held(&rig);
        rig.press(Key::ArrowRight);
        rig.press(Key::Enter);
        assert_eq!(held(&rig), (FROM + 5.0, Source::OwnerSet));
        rig.harness
            .get_by_label_contains("Heading of Gate on the map: ");
        if by_key {
            rig.harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
            rig.harness.run();
        } else {
            rig.enter(UNDO);
        }
        assert_eq!(held(&rig), before);
        assert!(rig.harness.query_by_label(UNDO).is_none());
    }
}

#[test]
fn undo_goes_away_when_the_heading_is_no_longer_the_one_it_set() {
    let mut rig = turning();
    rig.press(Key::ArrowRight);
    rig.press(Key::Enter);
    rig.harness.get_by_role_and_label(Role::Button, UNDO);
    let view = rig.edits()[0].0.clone();
    let edit = SitemapMsg::Edit(view, OwnerEdit::CameraYaw(150.0));
    effects(&mut rig.state.borrow_mut(), edit);
    rig.harness.run();
    assert!(rig.harness.query_by_label(UNDO).is_none());
    assert_eq!(held(&rig).0, 150.0);
}

#[test]
fn neither_a_new_heading_nor_its_undo_moves_a_camera() {
    let mut rig = turning();
    rig.press(Key::ArrowRight);
    rig.press(Key::Enter);
    rig.enter(UNDO);
    let mut state = a_map();
    for msg in rig.msgs.take() {
        assert!(matches!(msg, Msg::Sitemap(_)), "{msg:?}");
        if matches!(msg, Msg::Sitemap(SitemapMsg::MapShown(_))) {
            continue;
        }
        for effect in crate::state::update(&mut state, msg) {
            assert!(matches!(effect, Effect::Sitemap(_)), "{effect:?}");
        }
    }
}
