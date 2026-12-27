//! The map toolbar: Re-scan, which builds the map again from the cameras, and "Forget learned
//! paths" (see `forget`). Zoom, the legend and the scale belong to the canvas, not here.

use eframe::egui::{self, accesskit::Role};

use super::cards::{break_row, text_width, tool_button};
use super::forget;
use super::prediction_info;
use super::router::MapState;
use crate::i18n::map::map2d;
use crate::sitemap::SitemapMsg;
use crate::state::{AppState, Msg};
use crate::ui::map::a11y::set_a11y;
use crate::ui::sitemap_view::prediction_switch;
use crate::ui::theme::{ButtonKind, size};

/// Whether Re-scan is offered: only over a built map the owner may change, while nothing runs.
pub(super) fn offers_rescan(state: &AppState, map: MapState) -> bool {
    state.sitemap.site.is_some() && !state.sitemap.read_only && map != MapState::Scanning
}

/// Draws the toolbar actions in the caller's row.
pub(super) fn show(
    ui: &mut egui::Ui,
    state: &AppState,
    map: MapState,
    prediction: Option<prediction_info::Shown<'_>>,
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
        prediction_info::show(ui, state, prediction);
    }
}
