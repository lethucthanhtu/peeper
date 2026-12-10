//! Who gets Escape on the Map screen. An open popup (the area picker) or a focused text field
//! (a side-panel number, a blind-spot name) handles Escape itself, as a cancel, so the map only
//! takes it when neither owns the keyboard. Otherwise the field would lose focus without seeing
//! Escape and commit its draft, and the popup would stay open.
//!
//! egui drops the focus on Escape before any widget runs, so "the field that owns the keyboard"
//! is the text field that had the focus at the end of the previous frame: [`remember`] keeps it.

use eframe::egui;

fn owner_key() -> egui::Id {
    egui::Id::unique("map.escape.text_owner")
}

/// The focused text field, if any. Called at the end of every Map frame.
pub(crate) fn remember(ctx: &egui::Context) {
    let owner = ctx
        .text_edit_focused()
        .then(|| ctx.memory(egui::Memory::focused))
        .flatten();
    ctx.data_mut(|d| d.insert_temp(owner_key(), owner));
}

/// Takes Escape for the map when it was pressed and nothing else owns it. `own` is a text field
/// of the caller that Escape may close with it (the zone bar's name field).
pub(crate) fn take(ctx: &egui::Context, own: Option<egui::Id>) -> bool {
    if egui::Popup::is_any_open(ctx) {
        return false;
    }
    let owner = ctx.data(|d| d.get_temp::<Option<egui::Id>>(owner_key()).flatten());
    if owner.is_some() && owner != own {
        return false;
    }
    ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
}
