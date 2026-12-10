//! The areas part of the built map's side panel: which area the open camera is in (with a
//! picker to move it) and the areas that have no camera on the map yet.

use camdeck_core::ids::DeviceId;
use camdeck_sitemap::CameraKey;
use eframe::egui::{self, RichText};

use crate::i18n::{self, Key};
use crate::sitemap::device_of;
use crate::state::{AppState, Msg};
use crate::ui::story_card::text::fill;
use crate::ui::theme::{self, space, text};

/// The area picker of the camera `open` (when one is open) and the names of the areas not on
/// the map (`unplaced`).
pub(crate) fn show(
    ui: &mut egui::Ui,
    state: &AppState,
    unplaced: &[String],
    open: Option<&CameraKey>,
    msgs: &mut Vec<Msg>,
) {
    if let Some(id) = open.and_then(|key| device_of(state, key)) {
        ui.add_space(space::XS);
        area_picker(ui, state, &id, msgs);
    }
    if !unplaced.is_empty() {
        ui.add_space(space::SM);
        ui.label(
            RichText::new(fill(
                Key::MapZonesUnplaced,
                &[("names", &unplaced.join(", "))],
            ))
            .font(theme::font(text::BODY_SM))
            .color(theme::palette().text_muted),
        );
    }
}

/// "Area [picker]": moves the camera to another area, or to none.
fn area_picker(ui: &mut egui::Ui, state: &AppState, camera: &DeviceId, msgs: &mut Vec<Msg>) {
    let current = state.area_of(camera).map(|a| a.id.clone());
    let name_of = |id: Option<&str>| -> String {
        id.and_then(|id| state.areas().iter().find(|a| a.id == id))
            .map_or_else(
                || i18n::t(Key::AreasUnassignedLabel).to_owned(),
                |a| a.name.clone(),
            )
    };
    let shown = name_of(current.as_deref());
    let mut pick = current.clone();
    let label = i18n::t(Key::MapCameraArea);
    ui.horizontal(|ui| {
        ui.label(label);
        let combo = egui::ComboBox::from_id_salt("map.camera.area")
            .selected_text(&shown)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut pick, None, name_of(None));
                for area in state.areas() {
                    ui.selectable_value(&mut pick, Some(area.id.clone()), &area.name);
                }
            })
            .response;
        combo.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, label));
        ui.ctx()
            .accesskit_node_builder(combo.id, |node| node.set_value(shown.as_str()));
    });
    if pick != current {
        msgs.push(Msg::AssignCameraToArea {
            camera: camera.clone(),
            area_id: pick,
        });
    }
}
