//! Screen reader helper shared by the map screens.

use eframe::egui::{self, accesskit::Role};

/// Sets the role and label (and a description) of a widget for a screen reader.
pub(crate) fn set_a11y(
    ui: &egui::Ui,
    resp: &egui::Response,
    role: Role,
    label: &str,
    desc: Option<&str>,
) {
    if role == Role::Button || role == Role::Label {
        resp.widget_info(|| egui::WidgetInfo::labeled(role, true, label));
    }
    ui.ctx().accesskit_node_builder(resp.id, |node| {
        node.set_role(role);
        node.set_label(label.to_owned());
        if role == Role::Label {
            // A screen reader (and kittest) reads a label's text from its value.
            node.set_value(label.to_owned());
        }
        if let Some(d) = desc {
            node.set_description(d.to_owned());
        }
    });
}
