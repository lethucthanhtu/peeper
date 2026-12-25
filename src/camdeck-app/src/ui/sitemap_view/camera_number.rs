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
use crate::ui::map::{placing, take};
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

/// Opens the editor of a fact in place of any other. The one already open keeps its draft.
pub(super) fn begin(mem: &mut ViewState, edit: Edit, change_button: egui::Id) {
    let same = |open: &NumberEdit| open.view == edit.view && open.fact == edit.fact;
    if !mem.number_edit.as_ref().is_some_and(same) {
        let new = NumberEdit::new(edit.view, edit.fact, edit.value, change_button);
        mem.number_edit = Some(new);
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
    let on_map = |pose| cx.on_map(&edit.view, pose);
    if !cx.site.cameras.get(&edit.view).is_some_and(on_map)
        || (edit.fact == Fact::Reach && cx.site.scale.label() == ConfidenceLabel::Low)
    {
        return None;
    }
    let ctx = ui.ctx().clone();
    let spec = spec(edit.fact, &cx.name(&edit.view.camera));
    if edit.view != *view {
        // Another camera was opened: its card has no place for this draft.
        return edit.draft(&spec).ok().flatten();
    }
    if tap == Some(Tap::Confirm(edit.fact)) {
        close(&ctx, mem, Some(edit.change_button));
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
    // While the editor is open, focused or not, Escape is its own: the hold keeps the Map from
    // closing. It is let go only to ask whether a popup, a dialog or another field has the key.
    let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
    placing(&ctx, false);
    if cx.state.dialogs.open.is_none() && take(&ctx, Some(response.id)) {
        close(&ctx, mem, Some(edit.change_button));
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
            close(&ctx, mem, enter.then_some(edit.change_button));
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
    placing(&ctx, true);
    mem.number_edit = Some(edit);
    None
}

/// Ends the editor, which [`show`] has taken out of `mem`: Escape is the Map's again unless a
/// camera is being placed, and the focus goes to `back` if given.
fn close(ctx: &egui::Context, mem: &ViewState, back: Option<egui::Id>) {
    placing(ctx, mem.placing.is_some());
    if let Some(back) = back {
        ctx.memory_mut(|m| m.request_focus(back));
    }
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
