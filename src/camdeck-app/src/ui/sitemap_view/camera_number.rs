//! The one in-progress field-of-view or reach correction on the 2D map.

use camdeck_geo::ConfidenceLabel;
use camdeck_sitemap::ViewKey;
use camdeck_sitemap::model::OwnerEdit;
use camdeck_sitemap::pose::CameraPose;
use eframe::egui;

use super::ViewState;
use super::edit::{self, NumberInput};
use super::markers::Ctx;
use super::words::num;
use crate::i18n::map::camera_facts as words;
use crate::sitemap::SitemapMsg;
use crate::ui::theme;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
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
}

/// Opens one editor and replaces any prior draft.
pub(super) fn begin(mem: &mut ViewState, edit: Edit, change_button: egui::Id) {
    mem.number_edit = Some(NumberEdit::new(
        edit.view,
        edit.fact,
        edit.value,
        change_button,
    ));
}

/// Draws the editor for the selected fact, clearing it when its view becomes invalid.
pub(super) fn show(
    ui: &mut egui::Ui,
    cx: &Ctx,
    mem: &mut ViewState,
    view: &ViewKey,
    pose: &CameraPose,
    action_clicked: bool,
) -> Option<SitemapMsg> {
    let edit = mem.number_edit.as_mut()?;
    if edit.view != *view
        || !cx.on_map(view, pose)
        || !cx.editable()
        || (edit.fact == Fact::Reach && cx.site.scale.label() == ConfidenceLabel::Low)
    {
        mem.number_edit = None;
        return None;
    }
    if action_clicked {
        mem.number_edit = None;
        return None;
    }

    let name = cx.name(&view.camera);
    let spec = match edit.fact {
        Fact::FieldOfView => NumberSpec {
            label: words::field_of_view_input(&name),
            range: limits(OwnerEdit::CameraHfov),
            make_edit: OwnerEdit::CameraHfov,
            error: words::field_of_view_range,
        },
        Fact::Reach => NumberSpec {
            label: words::reach_input(&name),
            range: limits(OwnerEdit::CameraReach),
            make_edit: OwnerEdit::CameraReach,
            error: words::reach_range,
        },
    };
    ui.add_space(theme::space::XS);
    let label_response = ui.label(&spec.label);
    let response = edit::number_field(
        ui,
        &mut edit.text,
        ("map2d", "camera-number", &edit.view),
        &label_response,
        cx.editable(),
        std::mem::take(&mut edit.focus_input),
    );
    if response.has_focus() {
        ui.scroll_to_rect(response.rect, Some(egui::Align::Center));
    }
    if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
        let back = edit.change_button;
        mem.number_edit = None;
        ui.memory_mut(|m| m.request_focus(back));
        return None;
    }
    if response.lost_focus() {
        if edit.text == edit.prefilled {
            mem.number_edit = None;
            return None;
        }
        match edit::number_result(&edit.text, spec.range.0, spec.range.1) {
            NumberInput::Commit(value) => {
                mem.number_edit = None;
                return Some(SitemapMsg::Edit(view.clone(), (spec.make_edit)(value)));
            }
            NumberInput::Invalid => {
                edit.invalid = true;
                edit.focus_input = true;
            }
        }
    }
    if edit.invalid {
        let message = (spec.error)(spec.range.0, spec.range.1);
        ui.colored_label(theme::palette().warning, &message);
        super::markers::set_a11y(
            ui,
            &response,
            egui::accesskit::Role::TextInput,
            &spec.label,
            Some(&message),
        );
    }
    None
}

/// The range is read through the sitemap's sanitiser, so this UI cannot drift from storage.
fn limits(make_edit: fn(f32) -> OwnerEdit) -> (f32, f32) {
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

/// Allowed values for one owner-edit variant.
pub(super) fn limits_for(make_edit: fn(f32) -> OwnerEdit) -> (f32, f32) {
    limits(make_edit)
}
