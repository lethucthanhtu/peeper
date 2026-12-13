//! Focus requests of the dialog button bar.

use eframe::egui;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};

use super::*;

/// The label of the focused button after a bar of Cancel (secondary) and Save (primary) is drawn
/// with `focus_primary`.
fn focused_after(focus_primary: bool) -> Option<String> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(480.0, 120.0))
        .with_context_setup(|ctx| {
            crate::i18n::install_fonts(ctx);
            super::super::install(ctx);
        })
        .build_ui(move |ui| {
            let actions = [
                DialogAction::secondary("Cancel"),
                DialogAction::primary("Save"),
            ];
            let _ = dialog_actions_with_focus(ui, &actions, focus_primary);
        });
    h.run_steps(3);
    h.get_all_by_role(Role::Button)
        .find(|n| n.accesskit_node().is_focused())
        .and_then(|n| n.accesskit_node().data().label().map(str::to_owned))
}

#[test]
fn focus_primary_puts_the_focus_on_the_primary_button() {
    assert_eq!(focused_after(true).as_deref(), Some("Save"));
}

#[test]
fn without_focus_primary_no_button_takes_the_focus() {
    assert_eq!(focused_after(false), None);
}
