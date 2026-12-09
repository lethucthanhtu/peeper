//! Tests of the segmented control: its accessible group and the arrow / Home / End keys.

use eframe::egui::accesskit::{Role, Toggled};
use eframe::egui::{self, Key};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};

use super::*;
use crate::ui::theme;

const NAME: &str = "At startup";
const LABELS: [&str; 3] = ["Alpha", "Beta", "Gamma"];

/// The control's value and the last value it reported as picked.
struct State {
    current: Option<u8>,
    picks: Vec<u8>,
}

fn control(ui: &mut egui::Ui, s: &mut State) {
    let options = [
        (0u8, None, LABELS[0]),
        (1, None, LABELS[1]),
        (2, None, LABELS[2]),
    ];
    if let Some(v) = segmented_control_named(ui, "test.seg", NAME, s.current, &options) {
        s.current = Some(v);
        s.picks.push(v);
    }
}

fn harness(current: Option<u8>) -> Harness<'static, State> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(400.0, 80.0))
        .with_context_setup(theme::install)
        .build_ui_state(
            control,
            State {
                current,
                picks: Vec::new(),
            },
        );
    h.run();
    h
}

fn focus(h: &mut Harness<'_, State>, label: &str) {
    h.get_by_role_and_label(Role::RadioButton, label).focus();
    h.run();
}

fn focused_label(h: &Harness<'_, State>) -> Option<String> {
    h.query_all_by_role(Role::RadioButton)
        .find(|n| n.accesskit_node().is_focused())
        .and_then(|n| n.accesskit_node().label())
}

#[test]
fn the_keys_move_to_the_neighbour_wrap_round_and_jump_to_the_ends() {
    let m = moved_index;
    assert_eq!(m(1, 3, Key::ArrowRight), Some(2));
    assert_eq!(
        m(2, 3, Key::ArrowRight),
        Some(0),
        "Right wraps to the first"
    );
    assert_eq!(m(1, 3, Key::ArrowDown), Some(2));
    assert_eq!(m(1, 3, Key::ArrowLeft), Some(0));
    assert_eq!(m(0, 3, Key::ArrowLeft), Some(2), "Left wraps to the last");
    assert_eq!(m(1, 3, Key::ArrowUp), Some(0));
    assert_eq!(m(2, 3, Key::Home), Some(0));
    assert_eq!(m(0, 3, Key::End), Some(2));
    assert_eq!(m(0, 1, Key::ArrowRight), Some(0), "one segment stays put");
    assert_eq!(m(0, 0, Key::ArrowRight), None, "nothing to move to");
    assert_eq!(m(0, 3, Key::Enter), None);
}

#[test]
fn the_group_is_a_named_radio_group_holding_the_segments() {
    let h = harness(Some(1));
    let group = h.get_by_role_and_label(Role::RadioGroup, NAME);
    assert_eq!(group.accesskit_node().label().as_deref(), Some(NAME));
    let labels: Vec<_> = h
        .query_all_by_role(Role::RadioButton)
        .filter_map(|n| n.accesskit_node().label())
        .collect();
    assert_eq!(labels, LABELS);
    for (i, label) in LABELS.iter().enumerate() {
        let node = h.get_by_role_and_label(Role::RadioButton, label);
        let want = if i == 1 {
            Toggled::True
        } else {
            Toggled::False
        };
        assert_eq!(node.accesskit_node().toggled(), Some(want), "{label}");
    }
}

#[test]
fn right_and_left_move_the_selection_and_the_focus() {
    let mut h = harness(Some(0));
    focus(&mut h, "Alpha");
    h.key_press(Key::ArrowRight);
    h.run();
    assert_eq!(h.state().current, Some(1));
    assert_eq!(focused_label(&h).as_deref(), Some("Beta"));
    h.key_press(Key::ArrowLeft);
    h.run();
    assert_eq!(h.state().current, Some(0));
    assert_eq!(focused_label(&h).as_deref(), Some("Alpha"));
    h.key_press(Key::ArrowLeft);
    h.run();
    assert_eq!(h.state().current, Some(2), "Left from the first wraps");
    assert_eq!(h.state().picks, [1, 0, 2], "one pick per key");
}

#[test]
fn up_and_down_work_like_left_and_right() {
    let mut h = harness(Some(0));
    focus(&mut h, "Alpha");
    h.key_press(Key::ArrowDown);
    h.run();
    assert_eq!(h.state().current, Some(1));
    h.key_press(Key::ArrowUp);
    h.run();
    assert_eq!(h.state().current, Some(0));
}

#[test]
fn home_and_end_jump_to_the_first_and_last_segment() {
    let mut h = harness(Some(1));
    focus(&mut h, "Beta");
    h.key_press(Key::End);
    h.run();
    assert_eq!(h.state().current, Some(2));
    assert_eq!(focused_label(&h).as_deref(), Some("Gamma"));
    h.key_press(Key::Home);
    h.run();
    assert_eq!(h.state().current, Some(0));
    assert_eq!(focused_label(&h).as_deref(), Some("Alpha"));
}

#[test]
fn a_key_on_the_selected_end_segment_reports_nothing_new() {
    let mut h = harness(Some(2));
    focus(&mut h, "Gamma");
    h.key_press(Key::End);
    h.run();
    assert_eq!(h.state().current, Some(2));
    assert!(
        h.state().picks.is_empty(),
        "End on the last one picks nothing"
    );
}

#[test]
fn an_arrow_key_does_nothing_while_the_control_has_no_focus() {
    let mut h = harness(Some(0));
    h.key_press(Key::ArrowRight);
    h.run();
    assert_eq!(h.state().current, Some(0));
    assert!(h.state().picks.is_empty());
}

#[test]
fn with_no_selection_an_arrow_picks_the_neighbour_of_the_focused_segment() {
    let mut h = harness(None);
    focus(&mut h, "Beta");
    h.key_press(Key::ArrowRight);
    h.run();
    assert_eq!(h.state().current, Some(2));
}

#[test]
fn clicking_a_segment_still_picks_it() {
    let mut h = harness(Some(0));
    h.get_by_role_and_label(Role::RadioButton, "Gamma").click();
    h.run();
    assert_eq!(h.state().current, Some(2));
}

#[test]
fn two_arrows_in_back_to_back_frames_move_two_segments() {
    let mut h = harness(Some(0));
    focus(&mut h, "Alpha");
    // One frame per press, with no settling frame between them.
    h.key_press(Key::ArrowRight);
    h.step();
    h.key_press(Key::ArrowRight);
    h.step();
    h.run();
    assert_eq!(h.state().current, Some(2));
    assert_eq!(focused_label(&h).as_deref(), Some("Gamma"));
    assert_eq!(h.state().picks, [1, 2], "one pick per key");
}

#[test]
fn keys_held_with_a_modifier_leave_the_choice_alone() {
    let mods = [
        ("Shift", egui::Modifiers::SHIFT),
        ("Alt", egui::Modifiers::ALT),
        ("Ctrl", egui::Modifiers::COMMAND),
    ];
    for (name, m) in mods {
        for key in [
            Key::ArrowRight,
            Key::ArrowLeft,
            Key::ArrowDown,
            Key::Home,
            Key::End,
        ] {
            let mut h = harness(Some(1));
            focus(&mut h, "Beta");
            h.key_press_modifiers(m, key);
            h.run();
            assert_eq!(h.state().current, Some(1), "{name}+{key:?}");
            assert!(h.state().picks.is_empty(), "{name}+{key:?} picks nothing");
            assert_eq!(focused_label(&h).as_deref(), Some("Beta"), "{name}+{key:?}");
        }
    }
}
