//! The map header actions: the New area / Manage areas / Back buttons. The title row around them
//! is drawn by `ui::map::view::header`.

use eframe::egui;

use super::new_area::NewAreaDraft;
use super::{Map2dState, MapFocus};
use crate::i18n::{self, Key};
use crate::state::Msg;
use crate::ui::map::view::cards::tool_button;
use crate::ui::theme::ButtonKind;

/// The three header buttons, left to right, in the caller's layout.
pub(crate) fn actions(ui: &mut egui::Ui, mem: &mut Map2dState, msgs: &mut Vec<Msg>) {
    let new_btn = tool_button(ui, ButtonKind::Secondary, i18n::t(Key::MapNewArea));
    mem.focus_if(&MapFocus::NewAreaButton, &new_btn);
    if new_btn.clicked() {
        if mem.creating_area.is_some() {
            mem.creating_area = None;
        } else {
            mem.creating_area = Some(NewAreaDraft {
                draft: String::new(),
                error: None,
                focus_input: true,
                field: None,
            });
        }
    }

    let manage_btn = tool_button(ui, ButtonKind::Ghost, i18n::t(Key::MapManageAreas));
    if manage_btn.clicked() {
        mem.open_area_settings = true;
    }

    let back_btn = tool_button(ui, ButtonKind::Secondary, i18n::t(Key::MapBackToGrid));
    if back_btn.clicked() {
        mem.return_focus_on_close = true;
        msgs.push(Msg::CloseMap);
    }
}
