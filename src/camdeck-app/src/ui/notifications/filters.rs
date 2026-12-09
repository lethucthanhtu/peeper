//! The label and accessible name of the two filter selectors above the list.

use super::*;

/// The label of the closed camera filter: the chosen camera, or "All cameras" while none is.
pub(super) fn camera_filter_label(state: &AppState) -> String {
    match state.notifications.filter_camera.as_ref() {
        Some(id) => state.display_name(id),
        None => i18n::t(Key::NotificationsFilterAllCameras).to_owned(),
    }
}

/// Gives a closed selector an accessible name (`name`, what it filters by) and its current
/// choice as the value, so a screen reader announces both, e.g. "Camera, All cameras".
pub(super) fn name_selector(ctx: &egui::Context, combo: &egui::Response, name: &str, choice: &str) {
    combo.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, name));
    ctx.accesskit_node_builder(combo.id, |node| node.set_value(choice));
}
