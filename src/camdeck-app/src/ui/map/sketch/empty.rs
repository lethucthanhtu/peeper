//! The empty state shown while no area exists yet.

use eframe::egui::{self, Align, RichText, Vec2, accesskit::Role};

use super::Map2dState;
use super::new_area::open_new_area_draft;
use crate::i18n::{self, Key};
use crate::state::Msg;
use crate::ui::icons::{self, Icon};
use crate::ui::theme::{self, ButtonKind, space, text};

pub(super) fn show_empty_state(
    ui: &mut egui::Ui,
    has_cameras: bool,
    has_suggestions: bool,
    mem: &mut Map2dState,
    msgs: &mut Vec<Msg>,
) {
    let pal = theme::palette();
    egui::ScrollArea::vertical()
        .id_salt("camdeck.map2d.empty")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let avail_w = ui.available_width();
            let card_w = 460.0_f32.min(avail_w).max(220.0);
            let top_pad = ((ui.available_height() - 260.0) * 0.35).max(space::LG);
            ui.add_space(top_pad);
            let side_pad = ((avail_w - card_w) * 0.5).max(0.0);
            ui.horizontal(|ui| {
                if side_pad > 0.0 {
                    ui.add_space(side_pad);
                }
                ui.allocate_ui(Vec2::new(card_w, 0.0), |ui| {
                    theme::settings_group(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            ui.add_space(space::MD);
                            icons::glyph(ui, Icon::Areas, 28.0, pal.text_muted);
                            ui.add_space(space::SM);
                            let title = i18n::t(Key::MapEmptyAreasTitle);
                            let heading = ui.label(
                                RichText::new(title)
                                    .font(theme::font_semibold(text::TITLE))
                                    .color(pal.text),
                            );
                            ui.ctx().accesskit_node_builder(heading.id, |node| {
                                node.set_role(Role::Heading);
                                node.set_label(title);
                            });
                            ui.add_space(space::XS);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(i18n::t(Key::MapEmptyAreasDesc))
                                        .font(theme::font(text::BODY))
                                        .color(pal.text_muted),
                                )
                                .halign(Align::Center)
                                .wrap(),
                            );
                            if has_cameras {
                                if has_suggestions {
                                    ui.add_space(space::XS);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(i18n::t(Key::MapEmptyAreasSuggestHint))
                                                .font(theme::font(text::BODY_SM))
                                                .color(pal.text_muted),
                                        )
                                        .halign(Align::Center)
                                        .wrap(),
                                    );
                                }
                                ui.add_space(space::MD);
                                if theme::add_button(
                                    ui,
                                    ButtonKind::Primary,
                                    i18n::t(Key::MapEmptyCreateArea),
                                    true,
                                )
                                .clicked()
                                {
                                    open_new_area_draft(mem);
                                }
                            } else {
                                ui.add_space(space::XS);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(i18n::t(Key::MapEmptyCameras))
                                            .font(theme::font(text::BODY_SM))
                                            .color(pal.text_muted),
                                    )
                                    .halign(Align::Center)
                                    .wrap(),
                                );
                                ui.add_space(space::MD);
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = space::SM;
                                    ui.add_space(
                                        ((ui.available_width() - mem.empty_row_width) * 0.5)
                                            .max(0.0),
                                    );
                                    let start = ui.cursor().left();
                                    if theme::add_button(
                                        ui,
                                        ButtonKind::Secondary,
                                        i18n::t(Key::MapEmptyCreateArea),
                                        true,
                                    )
                                    .clicked()
                                    {
                                        open_new_area_draft(mem);
                                    }
                                    if theme::add_button(
                                        ui,
                                        ButtonKind::Primary,
                                        i18n::add_camera(),
                                        true,
                                    )
                                    .clicked()
                                    {
                                        msgs.push(Msg::OpenAddCamera);
                                    }
                                    mem.empty_row_width = ui.min_rect().right() - start;
                                });
                            }
                            ui.add_space(space::MD);
                        });
                    });
                });
            });
        });
}
