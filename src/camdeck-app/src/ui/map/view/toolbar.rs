//! The map toolbar: Re-scan, which builds the map again from the cameras, and "Forget learned
//! paths" (see `forget`). Zoom, the legend and the scale belong to the canvas, not here.

use eframe::egui::{self, accesskit::Role};

use super::cards::{break_row, text_width, tool_button};
use super::forget;
use super::router::MapState;
use crate::i18n::map::map2d;
use crate::sitemap::SitemapMsg;
use crate::state::{AppState, Msg};
use crate::story::PredictionState;
use crate::ui::icons::{self, Icon};
use crate::ui::map::a11y::set_a11y;
use crate::ui::sitemap_view::prediction_switch;
use crate::ui::theme::{self, ButtonKind, radius, size, space};

/// Whether Re-scan is offered: only over a built map the owner may change, while nothing runs.
pub(super) fn offers_rescan(state: &AppState, map: MapState) -> bool {
    state.sitemap.site.is_some() && !state.sitemap.read_only && map != MapState::Scanning
}

/// Draws the toolbar actions in the caller's row.
pub(super) fn show(
    ui: &mut egui::Ui,
    state: &AppState,
    map: MapState,
    prediction: Option<&PredictionState>,
    msgs: &mut Vec<Msg>,
) {
    if offers_rescan(state, map) {
        let label = map2d::rescan();
        let resp = tool_button(ui, ButtonKind::Secondary, label);
        set_a11y(ui, &resp, Role::Button, label, None);
        if resp.clicked() {
            msgs.push(Msg::Sitemap(SitemapMsg::StartBuild));
        }
    }
    if forget::offered(state) {
        forget::show(ui, msgs);
    }
    // The words, the switch and the info button stay together in one row.
    let words = crate::i18n::map::predict_view::switch();
    let gap = ui.spacing().item_spacing.x;
    let group = text_width(ui, words, egui::TextStyle::Body.resolve(ui.style()))
        + gap
        + size::TOGGLE_W
        + gap
        + size::ICON_BUTTON;
    break_row(ui, group);
    ui.label(words);
    if let Some(msg) = prediction_switch(ui, state) {
        msgs.push(msg);
    }
    if let Some(prediction) = prediction {
        prediction_info(ui, prediction);
    }
}

fn prediction_info(ui: &mut egui::Ui, prediction: &PredictionState) {
    let say = crate::i18n::map::predict_view::about();
    let info = icons::button(ui, Icon::Info, say, true, false);
    let id = ui.make_persistent_id(("map2d", "prediction", "about"));
    let command = info.clicked().then_some(egui::SetOpenCommand::Bool(true));
    let mut escaped = false;
    let popup = egui::Popup::new(id, ui.ctx().clone(), info.rect, ui.layer_id())
        .open_memory(command)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .width(300.0)
        .frame(
            theme::popup_frame(theme::palette())
                .corner_radius(radius::POPUP)
                .inner_margin(space::S14)
                .shadow(theme::toast_shadow()),
        )
        .accessible_name(say);
    popup.show(|ui| {
        escaped = ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if escaped {
            egui::Popup::close_id(ui.ctx(), id);
            return;
        }
        egui::ScrollArea::vertical()
            .max_height(260.0)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(crate::i18n::map::predict_view::panel_body());
                ui.add_space(space::SM);
                match prediction {
                    PredictionState::Off => {
                        ui.label(crate::i18n::map::predict::off());
                        ui.label(crate::i18n::map::predict_view::counts_continue());
                    }
                    PredictionState::TrackingOff => {
                        ui.label(crate::i18n::map::predict::tracking_off());
                    }
                    PredictionState::On(model) => {
                        if model.stories.iter().any(|story| {
                            story
                                .chips
                                .iter()
                                .any(|chip| matches!(chip.geometry, crate::story::Geometry::None))
                        }) {
                            ui.label(crate::i18n::map::predict_view::no_map_position());
                        }
                    }
                }
            });
    });
    if escaped {
        ui.memory_mut(|memory| memory.request_focus(info.id));
    }
}
