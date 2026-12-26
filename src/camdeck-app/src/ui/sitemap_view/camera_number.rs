//! The one in-progress field-of-view or reach correction on the 2D map.

use camdeck_geo::ConfidenceLabel;
use camdeck_sitemap::ViewKey;
use camdeck_sitemap::model::OwnerEdit;
use eframe::egui;

use super::ViewState;
use super::edit::{self, NumberInput};
use super::markers::Ctx;
use super::words::num;
use crate::i18n::map::camera_facts as words;
use crate::sitemap::SitemapMsg;
use crate::ui::map::{editor, forget_text_owner, take};
use crate::ui::theme;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(super) enum Fact {
    FieldOfView,
    Reach,
}

pub(super) struct Edit {
    pub(super) view: ViewKey,
    pub(super) fact: Fact,
    pub(super) value: f32,
}

#[derive(Debug)]
pub(super) struct NumberEdit {
    pub(super) view: ViewKey,
    pub(super) fact: Fact,
    pub(super) text: String,
    pub(super) prefilled: String,
    pub(super) invalid: bool,
    pub(super) change_button: egui::Id,
    pub(super) input: Option<egui::Id>,
    focus_input: bool,
}

struct NumberSpec {
    label: String,
    range: (f32, f32),
    make_edit: fn(f32) -> OwnerEdit,
    error: fn(f32, f32) -> String,
}

impl NumberEdit {
    pub(super) fn new(view: ViewKey, fact: Fact, value: f32, change_button: egui::Id) -> Self {
        let text = num(value);
        Self {
            view,
            fact,
            prefilled: text.clone(),
            text,
            invalid: false,
            change_button,
            input: None,
            focus_input: true,
        }
    }

    /// The edit to save, none when the text is unchanged, or an error when it is not a number
    /// the map can store.
    fn draft(&self, spec: &NumberSpec) -> Result<Option<SitemapMsg>, ()> {
        if self.text == self.prefilled {
            return Ok(None);
        }
        match edit::number_result(&self.text, spec.range.0, spec.range.1) {
            NumberInput::Commit(value) => {
                let edit = (spec.make_edit)(value);
                Ok(Some(SitemapMsg::Edit(self.view.clone(), edit)))
            }
            NumberInput::Invalid => Err(()),
        }
    }
}

/// A tap on the card in this frame, as far as an open editor cares.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Tap {
    /// Keep the shown value of this fact as the owner's.
    Confirm(Fact),
    /// Open the editor of this fact.
    Change(Fact),
    /// Any other link of the card.
    Other,
}

/// Opens the editor of a fact in place of any other.
pub(super) fn begin(ctx: &egui::Context, mem: &mut ViewState, edit: Edit, change_button: egui::Id) {
    let same = |open: &NumberEdit| open.view == edit.view && open.fact == edit.fact;
    if !mem.number_edit.as_ref().is_some_and(same) {
        if let Some(open) = mem.number_edit.take() {
            close(ctx, None, open.input);
        }
        let new = NumberEdit::new(edit.view, edit.fact, edit.value, change_button);
        mem.number_edit = Some(new);
        editor(ctx, true);
        ctx.request_repaint();
    }
}

/// Draws the editor on the card of `view`, the open camera. Returns the edit to save when the
/// person leaves a changed, valid draft in any way, for the camera it was typed for; the caller
/// sends the edit of a [`Tap::Confirm`] itself.
pub(super) fn show(
    ui: &mut egui::Ui,
    cx: &Ctx,
    mem: &mut ViewState,
    view: &ViewKey,
    tap: Option<Tap>,
) -> Option<SitemapMsg> {
    let mut edit = mem.number_edit.take()?;
    let ctx = ui.ctx().clone();
    let on_map = |pose| cx.on_map(&edit.view, pose);
    if !cx.site.cameras.get(&edit.view).is_some_and(on_map)
        || (edit.fact == Fact::Reach && cx.site.scale.label() == ConfidenceLabel::Low)
    {
        close(&ctx, None, edit.input);
        return None;
    }
    let spec = spec(edit.fact, &cx.name(&edit.view.camera));
    if edit.view != *view {
        // Another camera was opened: its card has no place for this draft.
        let saved = edit.draft(&spec).ok().flatten();
        close(&ctx, None, edit.input);
        return saved;
    }
    if tap == Some(Tap::Confirm(edit.fact)) {
        close(&ctx, Some(edit.change_button), edit.input);
        return None;
    }

    ui.add_space(theme::space::XS);
    let label_response = ui.label(&spec.label);
    let response = edit::number_field(
        ui,
        &mut edit.text,
        ("map2d", "camera-number", &edit.view, edit.fact),
        &label_response,
        true,
        std::mem::take(&mut edit.focus_input),
    );
    if response.changed() {
        edit.invalid = false;
    }
    // Let the editor handle Escape, even when its field is unfocused; the hold prevents Map
    // controls from taking the same key earlier in this frame.
    let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
    editor(&ctx, false);
    if cx.state.dialogs.open.is_none() && take(&ctx, Some(response.id)) {
        close(&ctx, Some(edit.change_button), Some(response.id));
        return None;
    }
    let enter = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    if tap == Some(Tap::Change(edit.fact)) || (response.lost_focus() && escape) {
        // Not a way out: Change of this same fact, or an Escape meant for something else (egui
        // drops the focus on any Escape).
        response.request_focus();
    } else if response.lost_focus() || tap.is_some() {
        if let Ok(sent) = edit.draft(&spec) {
            // Enter stays on the card; a click or Tab already chose where the focus goes.
            close(&ctx, enter.then_some(edit.change_button), Some(response.id));
            return sent;
        }
        edit.invalid = true;
        if enter {
            response.request_focus();
        }
    }
    if edit.invalid {
        let message = (spec.error)(spec.range.0, spec.range.1);
        let error = ui.colored_label(theme::palette().warning, &message);
        ctx.accesskit_node_builder(error.id, |node| {
            node.set_live(egui::accesskit::Live::Assertive);
        });
        super::markers::set_a11y(
            ui,
            &response,
            egui::accesskit::Role::TextInput,
            &spec.label,
            Some(&message),
        );
    }
    edit.input = Some(response.id);
    editor(&ctx, true);
    mem.number_edit = Some(edit);
    None
}

/// Ends an editor and returns focus to `back` if given.
pub(super) fn close(ctx: &egui::Context, back: Option<egui::Id>, input: Option<egui::Id>) {
    editor(ctx, false);
    if let Some(input) = input {
        ctx.memory_mut(|memory| {
            if memory.focused() == Some(input) {
                memory.surrender_focus(input);
            }
        });
    }
    forget_text_owner(ctx, input);
    if let Some(back) = back {
        ctx.memory_mut(|m| m.request_focus(back));
    }
    ctx.request_repaint();
}

pub(super) fn save_on_leave(
    ctx: &egui::Context,
    mem: &mut ViewState,
    name: &str,
    can_save: bool,
) -> Option<SitemapMsg> {
    let edit = mem.number_edit.take()?;
    let saved = can_save
        .then(|| edit.draft(&spec(edit.fact, name)).ok().flatten())
        .flatten();
    close(ctx, None, edit.input);
    saved
}

/// The words, range and edit of the number of `fact` for the camera called `name`.
fn spec(fact: Fact, name: &str) -> NumberSpec {
    match fact {
        Fact::FieldOfView => NumberSpec {
            label: words::field_of_view_input(name),
            range: limits_for(OwnerEdit::CameraHfov),
            make_edit: OwnerEdit::CameraHfov,
            error: words::field_of_view_range,
        },
        Fact::Reach => NumberSpec {
            label: words::reach_input(name),
            range: limits_for(OwnerEdit::CameraReach),
            make_edit: OwnerEdit::CameraReach,
            error: words::reach_range,
        },
    }
}

/// The range is read through the sitemap's sanitiser, so this UI cannot drift from storage.
pub(super) fn limits_for(make_edit: fn(f32) -> OwnerEdit) -> (f32, f32) {
    let value = |n| match crate::sitemap::clean_edit(make_edit(n)) {
        Some(OwnerEdit::CameraHfov(value) | OwnerEdit::CameraReach(value)) => Some(value),
        _ => None,
    };
    (
        value(-f32::MAX).unwrap_or(0.0),
        value(f32::MAX).unwrap_or(0.0),
    )
}

/// Whether `value` can be confirmed without the reducer changing it.
pub(super) fn confirmable(value: f32, range: (f32, f32)) -> bool {
    value.is_finite() && (range.0..=range.1).contains(&value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_an_editor_surrenders_its_focus() {
        let ctx = egui::Context::default();
        let input = egui::Id::unique("number-editor-input");
        ctx.memory_mut(|memory| memory.request_focus(input));

        close(&ctx, None, Some(input));

        assert_ne!(ctx.memory(egui::Memory::focused), Some(input));
    }
}
