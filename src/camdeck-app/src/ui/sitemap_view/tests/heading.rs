//! The map never asking which way a camera looks (ADR-0078 §3). Synthetic cameras only.

use eframe::egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};

use super::{empty_site, rig, state_with_map};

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
