//! What follows a correction and the list summary of the map: Confirm says so politely, Undo by
//! button, by Ctrl+Z and by time, and the cameras said as a list in keyboard order. Synthetic
//! fixture only.

use eframe::egui::{self, Key, Modifiers, accesskit::Role};
use egui_kittest::kittest::{NodeT, Queryable};

use super::correct::{corrected, facts, rig_with, toast_up, yard_outdoor};
use super::{Rig, camera_name};
use crate::i18n::map::map2d_edit as say;
use crate::ui::map::view::toast::STAY_S;
use crate::ui::sitemap_view::ViewState;

/// Moves the clock `secs` on and draws a frame.
pub(super) fn wait(rig: &mut Rig, secs: f64) {
    let now = rig.harness.ctx.input(|i| i.time);
    rig.harness.input_mut().time = Some(now + secs);
    rig.harness.step();
    rig.harness.run();
}

#[test]
fn confirm_sends_the_existing_edit_message_and_says_so_politely() {
    let rig = corrected();
    let sent = facts(&rig);
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(sent[0].contains("Indoor"), "{sent:?}");
    let words = "Yard set to indoor. Source changed to Owner (100%). Undo available for 10 \
        seconds. The time stops while you point at or focus Undo.";
    let status = rig.harness.get_by_role(Role::Status);
    let node = status.accesskit_node();
    assert_eq!(node.label().as_deref(), Some(words));
    assert_eq!(node.live(), egui::accesskit::Live::Polite);
    let said = rig.harness.query_all_by_label_contains("Source changed");
    assert_eq!(said.count(), 1, "the toast is said once");
}

#[test]
fn undo_sends_the_value_from_before() {
    let mut rig = corrected();
    rig.harness
        .get_by_role_and_label(Role::Button, say::undo())
        .click();
    rig.harness.run();
    let sent = facts(&rig);
    assert_eq!(sent.len(), 2, "{sent:?}");
    assert!(sent[1].contains("Unknown"), "{sent:?}");
    assert!(!toast_up(&rig));
}

#[test]
fn ctrl_z_undoes() {
    let mut rig = corrected();
    rig.harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    rig.harness.run();
    let sent = facts(&rig);
    assert_eq!(sent.len(), 2, "{sent:?}");
    assert!(sent[1].contains("Unknown"), "{sent:?}");
    assert!(!toast_up(&rig));
}

#[test]
fn the_toast_goes_after_ten_idle_seconds() {
    let mut rig = corrected();
    wait(&mut rig, STAY_S - 1.0);
    assert!(toast_up(&rig), "still up before ten seconds");
    wait(&mut rig, 1.5);
    assert!(!toast_up(&rig));
    assert_eq!(facts(&rig).len(), 1, "time sends nothing back");
}

#[test]
fn hovering_the_toast_pauses_it() {
    let mut rig = corrected();
    let undo = rig.harness.get_by_role_and_label(Role::Button, say::undo());
    rig.harness.hover_at(undo.rect().center());
    rig.harness.run();
    wait(&mut rig, STAY_S + 5.0);
    assert!(toast_up(&rig), "a hovered toast stays");
}

#[test]
fn the_summary_list_says_the_cameras_in_keyboard_order() {
    let state = yard_outdoor();
    let spoken = [camera_name(&state, 0), camera_name(&state, 1)];
    let mut rig = rig_with(state, ViewState::default());
    let list = rig.harness.get_by_role(Role::List);
    assert_eq!(
        list.accesskit_node().label().as_deref(),
        Some(say::summary_list())
    );
    let items: Vec<(String, String)> = list
        .accesskit_node()
        .children()
        .filter(|n| n.role() == Role::ListItem)
        .map(|n| {
            (
                n.label().unwrap_or_default(),
                n.description().unwrap_or_default(),
            )
        })
        .collect();
    let names: Vec<&str> = items.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["Gate", "Yard"]);
    // The order Tab reaches the chips in.
    let mut tabbed: Vec<String> = Vec::new();
    for _ in 0..40 {
        rig.harness.key_press(Key::Tab);
        rig.harness.run();
        let at = rig
            .harness
            .query_all_by_role(Role::Button)
            .find(|b| b.accesskit_node().is_focused())
            .and_then(|b| b.accesskit_node().label());
        if let Some(at) = at.filter(|l| spoken.contains(l) && !tabbed.contains(l)) {
            tabbed.push(at);
        }
    }
    let said: Vec<String> = items.into_iter().map(|(_, d)| d).collect();
    assert_eq!(said, tabbed);
}

#[test]
fn time_held_is_not_counted_once_the_pointer_leaves() {
    let mut rig = corrected();
    let undo = rig.harness.get_by_role_and_label(Role::Button, say::undo());
    rig.harness.hover_at(undo.rect().center());
    rig.harness.run();
    wait(&mut rig, STAY_S - 1.0);
    rig.harness.hover_at(egui::pos2(1.0, 1.0));
    rig.harness.run();
    wait(&mut rig, 1.0);
    assert!(toast_up(&rig), "the held seconds were not idle");
}
