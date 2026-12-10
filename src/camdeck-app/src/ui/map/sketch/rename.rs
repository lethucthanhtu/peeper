//! The inline rename editor of an area and the validation error strip under the canvas.

use camdeck_config::areas::{MAX_AREA_NAME_CHARS, ResolvedAreaRect};
use eframe::egui::{self, CornerRadius, Rect, RichText, Vec2, accesskit::Live, accesskit::Role};

use super::name::{NameError, name_error_text, validate_name};
use super::{Map2dState, MapFocus};
use crate::i18n::{self, Key};
use crate::state::{AppState, Msg};
use crate::ui::icons::{self, Icon};
use crate::ui::map::a11y::set_a11y;
use crate::ui::theme::{self, radius, size, space, text};

#[derive(Clone, Debug)]
pub(super) struct InlineRename {
    pub(super) area_id: String,
    pub(super) draft: String,
    pub(super) error: Option<NameError>,
    pub(super) focus_input: bool,
    /// The name field, once drawn: Escape there cancels the rename.
    pub(super) field: Option<egui::Id>,
}

pub(super) fn show_inline_rename(
    ui: &mut egui::Ui,
    state: &AppState,
    header_rect: Rect,
    area: &ResolvedAreaRect,
    current_name: &str,
    mem: &mut Map2dState,
    msgs: &mut Vec<Msg>,
) {
    let pal = theme::palette();
    let Some(mut ren) = mem.renaming.take() else {
        return;
    };
    let mut keep = true;
    let rename_a11y = i18n::areas_rename_a11y(current_name);
    let inner = header_rect.shrink2(Vec2::new(space::SM, space::XS));
    ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = space::XS;
            let edit_w = (inner.width() - 120.0).max(80.0);
            let edit = ui.add(
                egui::TextEdit::singleline(&mut ren.draft)
                    .id_salt(("map2d.rename", &area.id))
                    .char_limit(MAX_AREA_NAME_CHARS)
                    .desired_width(edit_w)
                    .min_size(Vec2::new(60.0, size::INPUT_H_SM)),
            );
            set_a11y(ui, &edit, Role::TextInput, &rename_a11y, None);
            ren.field = Some(edit.id);
            if std::mem::take(&mut ren.focus_input) {
                edit.request_focus();
            }
            if edit.changed() {
                ren.error = None;
            }
            let submitted = theme::text_edit_enter(ui, &edit);
            let validation = validate_name(state, &ren.draft, Some(&area.id));
            let can_save = validation.is_ok();
            let save_btn = ui.add_enabled(
                can_save,
                egui::Button::new(
                    RichText::new(i18n::t(Key::Save))
                        .font(theme::font_semibold(text::CAPTION))
                        .color(if can_save {
                            pal.on_accent
                        } else {
                            pal.text_muted
                        }),
                )
                .fill(if can_save {
                    pal.accent_fill
                } else {
                    pal.bg_hover
                })
                .corner_radius(CornerRadius::same(radius::MD)),
            );
            if save_btn.clicked() || submitted {
                match validate_name(state, &ren.draft, Some(&area.id)) {
                    Ok(clean) => {
                        if clean != current_name {
                            mem.announce(i18n::map_status_renamed_area(&clean));
                            msgs.push(Msg::RenameArea {
                                id: area.id.clone(),
                                name: clean,
                            });
                        }
                        keep = false;
                        mem.schedule_focus(ui.ctx(), MapFocus::Area(area.id.clone()));
                    }
                    Err(err) => {
                        ren.error = Some(err);
                    }
                }
            }
        });
    });
    if keep {
        mem.renaming = Some(ren);
    }
}

/// The validation error of the inline rename, drawn under the canvas so no marker can cover it.
/// A real label with an assertive live region; the region stays mounted while the editor is open.
pub(super) fn show_error_strip(ui: &mut egui::Ui, mem: &Map2dState) {
    let pal = theme::palette();
    if let Some(ren) = &mem.renaming {
        ui.add_space(space::XS);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = space::S6;
            if let Some(err) = ren.error {
                icons::glyph(ui, Icon::Warning, 14.0, pal.danger);
                let err_lbl = ui.label(
                    RichText::new(name_error_text(err))
                        .font(theme::font(text::BODY_SM))
                        .color(pal.danger),
                );
                ui.ctx().accesskit_node_builder(err_lbl.id, |node| {
                    node.set_live(Live::Assertive);
                });
            } else {
                // Keep the assertive live region mounted while inline rename is open so screen
                // readers announce the first validation error immediately when text appears.
                let placeholder = ui.label(
                    RichText::new("")
                        .font(theme::font(text::BODY_SM))
                        .color(pal.danger),
                );
                ui.ctx().accesskit_node_builder(placeholder.id, |node| {
                    node.set_live(Live::Assertive);
                });
            }
        });
    }
}
