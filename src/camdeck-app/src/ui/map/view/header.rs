//! The header row of the Map screen: the title and its muted subtitle on the left, then the area
//! actions (New area, Manage areas, Back) and the toolbar.

use eframe::egui::{self, Align, Layout, RichText};

use super::router::MapState;
use super::toolbar;
use crate::i18n::map::map2d;
use crate::state::{AppState, Msg};
use crate::ui::map::sketch::{self, Map2dState};
use crate::ui::theme::{self, space, text};

/// Draws the header row. Its buttons keep the order a keyboard user tabs through: New area,
/// Manage areas, Back, then the toolbar.
pub(super) fn show(
    ui: &mut egui::Ui,
    state: &AppState,
    map: MapState,
    mem: &mut Map2dState,
    msgs: &mut Vec<Msg>,
) {
    let pal = theme::palette();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = space::SM;
        ui.label(
            RichText::new(map2d::title())
                .font(theme::font_semibold(text::HEADING))
                .color(pal.text),
        );
        ui.label(
            RichText::new(map2d::subtitle())
                .font(theme::font(text::BODY_SM))
                .color(pal.text_muted),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = space::SM;
                sketch::actions(ui, mem, msgs);
                toolbar::show(ui, state, map, msgs);
            });
        });
    });
    ui.add_space(space::SM);
}
