//! The inline "New area" draft row under the header.

use camdeck_config::areas::MAX_AREA_NAME_CHARS;
use eframe::egui::RichText;
use eframe::egui::{self, Vec2, accesskit::Live};

use super::name::{NameError, name_error_text, validate_name};
use super::{Map2dState, MapFocus};
use crate::i18n::{self, Key};
use crate::state::{AppState, Msg};
use crate::ui::theme::{self, ButtonKind, size, space, text};

#[derive(Clone, Debug)]
pub(super) struct NewAreaDraft {
    pub(super) draft: String,
    pub(super) error: Option<NameError>,
    pub(super) focus_input: bool,
    /// The name field, once drawn: Escape there cancels the draft.
    pub(super) field: Option<egui::Id>,
}

pub(super) fn show_new_area_bar(
    ui: &mut egui::Ui,
    state: &AppState,
    mem: &mut Map2dState,
    msgs: &mut Vec<Msg>,
) {
    let pal = theme::palette();
    let Some(mut draft) = mem.creating_area.take() else {
        return;
    };
    let mut keep = true;
    theme::settings_group(ui, |ui| {
        ui.add_space(space::XS);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = space::SM;
            let lbl = ui.label(
                RichText::new(i18n::t(Key::AreasNewLabel))
                    .font(theme::font_semibold(text::BODY_SM))
                    .color(pal.text),
            );
            let edit = ui.add(
                egui::TextEdit::singleline(&mut draft.draft)
                    .id_salt("camdeck.map2d.new_area")
                    .hint_text(i18n::t(Key::AreasNewPlaceholder))
                    .char_limit(MAX_AREA_NAME_CHARS)
                    .desired_width(220.0)
                    .min_size(Vec2::new(140.0, size::INPUT_H_SM)),
            );
            let edit = edit.labelled_by(lbl.id);
            draft.field = Some(edit.id);
            if std::mem::take(&mut draft.focus_input) {
                edit.request_focus();
            }
            if edit.changed() {
                draft.error = None;
            }
            let submitted = theme::text_edit_enter(ui, &edit);
            let validation = validate_name(state, &draft.draft, None);
            let can_create = validation.is_ok();
            let cancel = theme::add_button(ui, ButtonKind::Secondary, i18n::t(Key::Cancel), true);
            if cancel.clicked() {
                keep = false;
                mem.schedule_focus(ui.ctx(), MapFocus::NewAreaButton);
            }
            let kind = if can_create {
                ButtonKind::Primary
            } else {
                ButtonKind::Secondary
            };
            let create = theme::add_button(ui, kind, i18n::t(Key::AreasCreate), can_create);
            if create.clicked() || submitted {
                match validate_name(state, &draft.draft, None) {
                    Ok(clean) => {
                        mem.dismissed_suggestions.remove(&clean.to_lowercase());
                        msgs.push(Msg::CreateArea { name: clean });
                        keep = false;
                        mem.schedule_focus(ui.ctx(), MapFocus::NewAreaButton);
                    }
                    Err(err) => {
                        draft.error = Some(err);
                    }
                }
            }
        });
        if let Some(err) = draft.error {
            ui.add_space(space::XS);
            let err_lbl = theme::danger_line(ui, name_error_text(err), text::BODY_SM);
            ui.ctx().accesskit_node_builder(err_lbl.id, |node| {
                node.set_live(Live::Assertive);
            });
        }
        ui.add_space(space::XS);
    });
    if keep {
        mem.creating_area = Some(draft);
    }
}

pub(super) fn open_new_area_draft(mem: &mut Map2dState) {
    mem.renaming = None;
    if let Some(draft) = mem.creating_area.as_mut() {
        draft.focus_input = true;
    } else {
        mem.creating_area = Some(NewAreaDraft {
            draft: String::new(),
            error: None,
            focus_input: true,
            field: None,
        });
    }
}
