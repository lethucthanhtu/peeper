//! The "Known distance to" editor: a placeholder until a camera is chosen, and a short "Saved"
//! line after a distance is stored.

use eframe::egui;
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable;

use super::{Rig, empty_site, rig, sent, state_with_map};

const PICKER: &str = "Known distance to";

/// The camera the picker shows, as a screen reader reads it.
fn picked(rig: &Rig) -> Option<String> {
    rig.harness
        .get_by_role_and_label(Role::ComboBox, PICKER)
        .value()
}

#[test]
fn the_camera_picker_says_choose_a_camera_until_one_is_chosen() {
    let mut rig = rig(state_with_map(2), empty_site());
    assert_eq!(picked(&rig).as_deref(), Some("Choose a camera"));
    rig.harness
        .get_by_role_and_label(Role::ComboBox, PICKER)
        .click();
    rig.harness.run();
    rig.harness
        .get_by_role_and_label(Role::Button, "Yard")
        .click();
    rig.harness.run();
    assert_eq!(picked(&rig).as_deref(), Some("Yard"));
}

#[test]
fn a_stored_distance_says_saved_with_the_metres() {
    let mut rig = rig(state_with_map(2), empty_site());
    rig.harness
        .get_by_role_and_label(Role::ComboBox, PICKER)
        .click();
    rig.harness.run();
    rig.harness
        .get_by_role_and_label(Role::Button, "Yard")
        .click();
    rig.harness.run();
    assert!(rig.harness.query_by_label("Saved: 12 m").is_none());
    rig.harness.get_by_label("Distance (m)").focus();
    rig.harness.get_by_label("Distance (m)").type_text("12");
    rig.harness.key_press(egui::Key::Enter);
    rig.harness.run();
    let sent = sent(&rig);
    assert!(
        sent.iter()
            .any(|m| m.contains("SetKnownDistance") && m.contains("metres: 12.0")),
        "{sent:?}"
    );
    rig.harness.get_by_label("Saved: 12 m");
}
