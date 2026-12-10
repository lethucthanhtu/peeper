//! The map header: title, summary and the New area / Auto arrange (sketch only) / Manage areas /
//! Back buttons.

use eframe::egui::{self, Align, Layout, RichText};

use super::new_area::NewAreaDraft;
use super::{Map2dState, MapFocus};
use crate::i18n::{self, Key};
use crate::state::{AppState, Msg};
use crate::ui::theme::{self, ButtonKind, space, text};

pub(super) fn show_header(
    ui: &mut egui::Ui,
    state: &AppState,
    camera_count: usize,
    sketch: bool,
    mem: &mut Map2dState,
    msgs: &mut Vec<Msg>,
) {
    let pal = theme::palette();
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = space::XXS;
            ui.label(
                RichText::new(i18n::t(Key::MapTitle))
                    .font(theme::font_semibold(text::HEADING))
                    .color(pal.text),
            );
            ui.label(
                RichText::new(i18n::map_summary(state.areas().len(), camera_count))
                    .font(theme::font(text::CAPTION))
                    .color(pal.text_muted),
            );
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = space::SM;

                let new_btn =
                    theme::add_button(ui, ButtonKind::Secondary, i18n::t(Key::MapNewArea), true);
                if mem.focus_target == Some(MapFocus::NewAreaButton) {
                    mem.focus_target = None;
                    new_btn.request_focus();
                }
                if new_btn.clicked() {
                    if mem.creating_area.is_some() {
                        mem.creating_area = None;
                    } else {
                        mem.renaming = None;
                        mem.creating_area = Some(NewAreaDraft {
                            draft: String::new(),
                            error: None,
                            focus_input: true,
                        });
                    }
                }

                // Auto arrange moves the sketch's boxes, so it only shows with the sketch.
                if sketch {
                    let has_custom = state.has_custom_map_positions();
                    let arrange_btn = theme::add_button(
                        ui,
                        ButtonKind::Ghost,
                        i18n::t(Key::MapAutoArrange),
                        has_custom,
                    )
                    .on_hover_text(i18n::t(Key::MapAutoArrangeTip));
                    if arrange_btn.clicked() {
                        msgs.push(Msg::ResetMapLayout);
                    }
                }

                let manage_btn =
                    theme::add_button(ui, ButtonKind::Ghost, i18n::t(Key::MapManageAreas), true);
                if manage_btn.clicked() {
                    mem.open_area_settings = true;
                }

                let back_btn =
                    theme::add_button(ui, ButtonKind::Secondary, i18n::t(Key::MapBackToGrid), true);
                if back_btn.clicked() {
                    mem.return_focus_on_close = true;
                    msgs.push(Msg::CloseMap);
                }
            });
        });
    });
}
