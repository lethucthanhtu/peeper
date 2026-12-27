//! The header row of the Map screen: a 44 px bar with the title and its muted subtitle on the
//! left, then, once a map is drawn, the area actions (New area, Manage areas, Back) and the
//! toolbar. In a window too narrow for all of them the tools go on in a second row, so the bar
//! never widens the screen. A 1 px line closes the bar.

use eframe::egui::{self, Align, Layout, RichText};

use super::router::MapState;
use super::toolbar;
use crate::i18n::map::map2d;
use crate::state::{AppState, Msg};
use crate::story::PredictionState;
use crate::ui::map::sketch::{self, Map2dState};
use crate::ui::theme::{self, size, space, text};

/// Whether the header carries its tools. With no map, while a scan runs and after a scan
/// failed it shows the title only: areas are made on a drawn map, and a failed scan offers
/// Retry in its banner.
pub(super) fn has_tools(map: MapState) -> bool {
    !matches!(map, MapState::Empty | MapState::Scanning | MapState::Failed)
}

/// Draws the header row. Its buttons keep the order a keyboard user tabs through: New area,
/// Manage areas, Back, then the toolbar.
pub(super) fn show(
    ui: &mut egui::Ui,
    state: &AppState,
    map: MapState,
    mem: &mut Map2dState,
    prediction: Option<&PredictionState>,
    msgs: &mut Vec<Msg>,
) {
    let pal = theme::palette();
    let row = ui
        .allocate_ui_with_layout(
            egui::vec2(ui.available_width(), size::TOOLBAR_H),
            Layout::left_to_right(Align::Center).with_main_wrap(true),
            |ui| {
                ui.set_min_size(egui::vec2(ui.available_width(), size::TOOLBAR_H));
                // A tool that does not fit moves to the next row whole; its words never break.
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                ui.spacing_mut().item_spacing = egui::vec2(space::MD, 0.0);
                ui.label(
                    RichText::new(map2d::title())
                        .font(theme::font_semibold(text::TITLE))
                        .color(pal.text),
                );
                ui.label(
                    RichText::new(map2d::subtitle())
                        .font(theme::font(text::BODY_SM))
                        .color(pal.text_muted),
                );
                if has_tools(map) {
                    ui.spacing_mut().item_spacing.x = space::SM;
                    sketch::actions(ui, mem, msgs);
                    toolbar::show(ui, state, map, prediction, msgs);
                }
            },
        )
        .response
        .rect;
    ui.painter().hline(
        row.x_range(),
        row.bottom() - 0.5,
        egui::Stroke::new(1.0, pal.border),
    );
    // The row already ends with the parent's item spacing; top it up to a 12 px gap.
    ui.add_space((space::MD - ui.spacing().item_spacing.y).max(0.0));
}
