//! Who gets Escape on the Map screen. An open popup (the area picker, a header menu), an open
//! inline question (see [`question`]) or a focused
//! text field (a side-panel number, a blind-spot name) handles Escape itself, as a cancel, so the
//! map only takes it when neither owns the keyboard. Otherwise the field would lose focus without
//! seeing Escape and commit its draft, and the popup would stay open.
//!
//! Both are read as they stood when the frame began, before any panel ran: egui drops the focus
//! on Escape before any widget runs, and a popup drawn above the map closes itself on Escape
//! without consuming the key. [`Guard`] keeps that snapshot. It only remembers a field focused
//! at the end of a Map frame, so a field from another screen never holds the Map's Escape.

use eframe::egui;

fn owner_key() -> egui::Id {
    egui::Id::unique("map.escape.text_owner")
}

fn popup_key() -> egui::Id {
    egui::Id::unique("map.escape.popup_open")
}

fn shown_key() -> egui::Id {
    egui::Id::unique("map.escape.shown_pass")
}

fn question_key() -> egui::Id {
    egui::Id::unique("map.escape.question_open")
}

/// Says whether an inline question (the "Forget learned paths" one) is open on the Map. It answers
/// Escape itself, as a cancel, so the map must not take it to close itself.
pub(crate) fn question(ctx: &egui::Context, open: bool) {
    ctx.data_mut(|d| d.insert_temp(question_key(), open));
}

/// Records, each frame, whether a popup was open when the frame began and, when the frame drew
/// the Map, which text field had the focus when it ended.
struct Guard;

impl egui::Plugin for Guard {
    fn debug_name(&self) -> &'static str {
        "map.escape"
    }

    fn on_begin_pass(&mut self, ui: &mut egui::Ui) {
        let open = egui::Popup::is_any_open(ui.ctx());
        ui.ctx().data_mut(|d| d.insert_temp(popup_key(), open));
    }

    fn on_end_pass(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx();
        let pass = ctx.cumulative_pass_nr();
        let shown = ctx.data(|d| d.get_temp::<u64>(shown_key())) == Some(pass);
        let owner = (shown && ctx.text_edit_focused())
            .then(|| ctx.memory(egui::Memory::focused))
            .flatten();
        ctx.data_mut(|d| d.insert_temp(owner_key(), owner));
    }
}

/// Starts the snapshot. Called once when the egui context is set up, so it also sees the first
/// Map frame: egui only runs a plugin from the pass after it is added. Adding it again is a no-op.
pub fn install(ctx: &egui::Context) {
    ctx.add_plugin(Guard);
}

/// Marks this frame as a Map frame. Called each Map frame.
pub(crate) fn shown(ctx: &egui::Context) {
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| d.insert_temp(shown_key(), pass));
}

/// Takes Escape for the map when it was pressed and nothing else owns it. `own` is a text field
/// of the caller that Escape may close with it (the zone bar's or the draft's name field).
pub(crate) fn take(ctx: &egui::Context, own: Option<egui::Id>) -> bool {
    let popup_at_start = ctx.data(|d| d.get_temp::<bool>(popup_key()).unwrap_or(false));
    if popup_at_start || egui::Popup::is_any_open(ctx) {
        return false;
    }
    if ctx.data(|d| d.get_temp::<bool>(question_key()).unwrap_or(false)) {
        return false;
    }
    let owner = ctx.data(|d| d.get_temp::<Option<egui::Id>>(owner_key()).flatten());
    if owner.is_some() && owner != own {
        return false;
    }
    ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
}
