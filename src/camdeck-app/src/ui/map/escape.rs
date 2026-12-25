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

fn owner_forget_key() -> egui::Id {
    egui::Id::unique("map.escape.text_owner_forget")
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

fn placing_key() -> egui::Id {
    egui::Id::unique("map.escape.placing")
}

fn editor_key() -> egui::Id {
    egui::Id::unique("map.escape.number_editor")
}

/// Says whether an inline question (the "Forget learned paths" one) is open on the Map. It answers
/// Escape itself, as a cancel, so the map must not take it to close itself. Said again in each
/// frame that draws the question: the pass is kept, so a question that is no longer drawn (a build
/// took over the screen) holds nothing. The Map is only ever drawn in the main window, so this and
/// [`take`] count the same passes.
pub(crate) fn question(ctx: &egui::Context, open: bool) {
    hold(ctx, question_key(), open);
}

/// The same for placing a camera by hand. It has its own key, as both can be on at once.
pub(crate) fn placing(ctx: &egui::Context, on: bool) {
    hold(ctx, placing_key(), on);
}

/// The number editor gets the first Escape, even while its field is unfocused.
pub(crate) fn editor(ctx: &egui::Context, on: bool) {
    hold(ctx, editor_key(), on);
}

pub(crate) fn forget_text_owner(ctx: &egui::Context, field: Option<egui::Id>) {
    let Some(field) = field else {
        return;
    };
    let owner = ctx.data(|d| d.get_temp::<Option<egui::Id>>(owner_key()).flatten());
    if owner == Some(field) {
        ctx.data_mut(|d| d.insert_temp(owner_key(), None::<egui::Id>));
    }
    ctx.data_mut(|d| d.insert_temp(owner_forget_key(), Some((ctx.cumulative_pass_nr(), field))));
}

pub(crate) fn forget_any_text_owner(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(owner_key(), None::<egui::Id>));
}

fn hold(ctx: &egui::Context, key: egui::Id, on: bool) {
    let pass = on.then(|| ctx.cumulative_pass_nr());
    ctx.data_mut(|d| d.insert_temp(key, pass));
}

/// Whether [`hold`] was on for `key` in this pass or the one before.
fn held(ctx: &egui::Context, key: egui::Id) -> bool {
    let since = ctx.data(|d| d.get_temp::<Option<u64>>(key).flatten());
    since.is_some_and(|pass| ctx.cumulative_pass_nr() <= pass + 1)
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
        let focused = ctx.memory(egui::Memory::focused);
        let forgotten = ctx
            .data(|d| {
                d.get_temp::<Option<(u64, egui::Id)>>(owner_forget_key())
                    .flatten()
            })
            .is_some_and(|(forgotten_pass, field)| {
                forgotten_pass == pass && Some(field) == focused
            });
        let owner = (!forgotten && shown && ctx.text_edit_focused())
            .then_some(focused)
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
    if held(ctx, question_key()) || held(ctx, placing_key()) {
        return false;
    }
    let owner = ctx.data(|d| d.get_temp::<Option<egui::Id>>(owner_key()).flatten());
    if owner.is_some() && owner != own {
        return false;
    }
    if held(ctx, editor_key()) && own.is_none_or(|id| owner != Some(id)) {
        return false;
    }
    ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unfocused_editor_keeps_escape_when_the_zone_bar_has_no_field() {
        let ctx = egui::Context::default();
        let mut took_escape = false;
        let input = egui::RawInput {
            events: vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: Some(egui::Key::Escape),
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..egui::RawInput::default()
        };
        crate::ui::theme::run_headless(&ctx, input, |ui| {
            editor(ui.ctx(), true);
            took_escape = take(ui.ctx(), None);
        });
        assert!(
            !took_escape,
            "the number editor owns Escape with no field owner"
        );
    }
}
