//! The heading field of the open camera, and the map never asking which way a camera looks
//! (ADR-0078 §3). Synthetic cameras only.

use eframe::egui;
use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};

use super::{empty_site, rig, sent, state_with_map};
use crate::state::AppState;

#[test]
fn a_built_map_has_no_heading_arrow_and_no_3d_toggle() {
    let rig = rig(state_with_map(2), empty_site());
    assert!(!rig.harness.query_all_by_role(Role::Slider).any(|n| {
        n.accesskit_node()
            .label()
            .is_some_and(|l| l.starts_with("Heading of"))
    }));
    assert!(
        rig.harness
            .query_by_role_and_label(Role::RadioButton, "3D")
            .is_none()
    );
}

/// A map whose cameras all face `yaw` degrees (as the app stores it, in [-180, 180)).
fn facing(yaw: f32) -> AppState {
    let mut state = state_with_map(2);
    if let Some(site) = state.sitemap.site.as_mut() {
        for pose in site.cameras.values_mut() {
            pose.yaw_deg.value = yaw;
        }
    }
    state
}

#[test]
fn the_heading_field_shows_whole_degrees_never_negative() {
    let rig = rig(facing(-90.0), empty_site());
    let field = rig.harness.get_by_label("Heading (degrees)");
    assert_eq!(field.value().as_deref(), Some("270"));
}

#[test]
fn the_heading_field_names_the_compass_point() {
    let rig = rig(facing(-90.0), empty_site());
    rig.harness.get_by_label("west");
}

#[test]
fn typing_a_heading_sends_the_owner_edit() {
    let mut rig = rig(facing(0.0), empty_site());
    rig.harness.get_by_label("Heading (degrees)").focus();
    rig.harness
        .key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    rig.harness
        .get_by_label("Heading (degrees)")
        .type_text("200");
    rig.harness.key_press(egui::Key::Enter);
    rig.harness.run();
    let want = format!("{:?}", camdeck_sitemap::model::OwnerEdit::CameraYaw(200.0));
    let sent = sent(&rig);
    assert!(
        sent.iter()
            .any(|m| m.contains("Edit(") && m.contains(&want)),
        "{sent:?}"
    );
}

#[test]
fn leaving_the_heading_field_unchanged_sends_nothing() {
    let mut rig = rig(facing(-90.0), empty_site());
    rig.harness.get_by_label("Heading (degrees)").focus();
    rig.harness.run();
    rig.harness.key_press(egui::Key::Enter);
    rig.harness.run();
    let sent = sent(&rig);
    assert!(!sent.iter().any(|m| m.contains("CameraYaw")), "{sent:?}");
}
