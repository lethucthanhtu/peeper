//! The rows of the camera card about what a camera sees: the way it looks, how wide and how far.

use camdeck_geo::{ConfidenceLabel, Source};
use camdeck_sitemap::ViewKey;
use camdeck_sitemap::facing::{Facing, FacingSource};
use camdeck_sitemap::model::OwnerEdit;
use camdeck_sitemap::pose::CameraPose;
use eframe::egui;

use super::facts::{Effect, Row, action, fact};
use crate::i18n::map::badge::{self as say, Word};
use crate::i18n::map::camera_facts as words;
use crate::i18n::map::facing as facing_say;
use crate::sitemap::SitemapMsg;
use crate::ui::sitemap_view::bearing::{self, Way};
use crate::ui::sitemap_view::edit::{self, NumberInput};
use crate::ui::sitemap_view::facing::way_word;
use crate::ui::sitemap_view::markers::Ctx;
use crate::ui::sitemap_view::words::num;
use crate::ui::sitemap_view::{canvas, mark};
use crate::ui::theme;

/// A camera fact whose Change action opens its number field.
pub(super) enum Edit {
    FieldOfView(ViewKey),
    Reach(ViewKey),
}

#[derive(Clone, Default)]
struct NumberDraft {
    text: String,
    invalid: bool,
}

struct NumberFieldSpec {
    value: f32,
    label: String,
    range: (f32, f32),
    make_edit: fn(f32) -> OwnerEdit,
    range_words: fn(f32, f32) -> String,
}

/// "Heading: Facing right · 90° · Low · Auto", with Confirm while the map's own heading is not the
/// owner's, and Change. A camera that moved says its heading is unsure and offers neither: a new
/// heading would not say where it looks now. `None` when the map has no heading.
pub(super) fn heading(cx: &Ctx, view: &ViewKey, pose: &CameraPose) -> Option<Row> {
    let (yaw, stored, guessed) = match mark::of(cx, view) {
        Some(Facing::Known(h)) => (h.yaw_deg, h.source == FacingSource::Stored, h.guessed),
        Some(Facing::Unknown) => {
            let value = Some(say::t(Word::Unsure).to_owned());
            let why = words::why_moved();
            return Some((fact(words::heading(), value, None, why), Vec::new()));
        }
        None if cx.known(view) => (pose.yaw_deg.value, true, false),
        None => return None,
    };
    // A heading read from the camera or a preset is the app's, whatever the stored one was.
    let from = if stored {
        source(pose.yaw_deg.source)
    } else {
        Word::Auto
    };
    let why = if guessed && from != Word::Owner {
        words::why_guess()
    } else {
        why(from)
    };
    let value = facing_say::row(way_word(Way::of(yaw)), bearing::shown_deg(yaw));
    let badge = Some((level(from, guessed), Some(from)));
    let mut fact = fact(words::heading(), Some(value), badge, why);
    let mut effects = Vec::new();
    let name = cx.name(&view.camera);
    if stored && from != Word::Owner {
        fact.actions
            .push(action(Word::Confirm, words::confirm_heading(&name)));
        let edit = SitemapMsg::Edit(view.clone(), OwnerEdit::CameraYaw(yaw));
        effects.push(Effect::Send(edit));
    }
    fact.actions
        .push(action(Word::Change, words::change_heading(&name)));
    effects.push(Effect::Aim(view.clone()));
    Some((fact, effects))
}

/// "Field of view: 76° · Fair · Default", with Confirm while the value is not the owner's and
/// Change to enter a value.
pub(super) fn field_of_view(cx: &Ctx, view: &ViewKey, pose: &CameraPose) -> Row {
    let hfov = &pose.hfov_deg;
    let from = source(hfov.source);
    let rough = hfov.label() == ConfidenceLabel::Low;
    let value = Some(format!("{}°", hfov.value.round()));
    let badge = Some((level(from, rough), Some(from)));
    let mut fact = fact(words::field_of_view(), value, badge, why(from));
    let mut effects = Vec::new();
    let name = cx.name(&view.camera);
    if from != Word::Owner {
        fact.actions
            .push(action(Word::Confirm, words::confirm_field_of_view(&name)));
        effects.push(Effect::Send(SitemapMsg::Edit(
            view.clone(),
            OwnerEdit::CameraHfov(hfov.value),
        )));
    }
    fact.actions
        .push(action(Word::Change, words::change_field_of_view(&name)));
    effects.push(Effect::Edit(Edit::FieldOfView(view.clone())));
    (fact, effects)
}

/// "Reach: 7.9 m · Fair · Auto": the length of the drawn cone, which the app works out. No metres
/// or actions while the scale is too rough to give any.
pub(super) fn reach(cx: &Ctx, view: &ViewKey, pose: &CameraPose) -> Row {
    let no_metres = cx.site.scale.label() == ConfidenceLabel::Low;
    if no_metres {
        let fact = fact(
            words::reach(),
            Some(say::t(Word::Unsure).to_owned()),
            Some((ConfidenceLabel::Low, Some(Word::Auto))),
            words::why_reach(),
        );
        return (fact, Vec::new());
    }
    let rough = canvas::unsure(cx.site, pose) || pose.hfov_deg.label() == ConfidenceLabel::Low;
    let (from, why) = if pose.reach_set_m.is_some() {
        (Word::Owner, words::why_owner())
    } else {
        (Word::Auto, words::why_reach())
    };
    let badge = Some((level(from, rough), Some(from)));
    let mut fact = fact(
        words::reach(),
        Some(format!("{} m", num(crate::sitemap::reach_m(pose)))),
        badge,
        why,
    );
    let mut effects = Vec::new();
    let name = cx.name(&view.camera);
    if from != Word::Owner {
        fact.actions
            .push(action(Word::Confirm, words::confirm_reach(&name)));
        effects.push(Effect::Send(SitemapMsg::Edit(
            view.clone(),
            OwnerEdit::CameraReach(crate::sitemap::reach_m(pose)),
        )));
    }
    fact.actions
        .push(action(Word::Change, words::change_reach(&name)));
    effects.push(Effect::Edit(Edit::Reach(view.clone())));
    (fact, effects)
}

/// Starts the number field for one camera fact. The value and error live only in egui memory, so
/// closing the Map loses an unfinished correction.
pub(super) fn begin_edit(ui: &mut egui::Ui, edit: Edit) {
    let (kind, view) = match edit {
        Edit::FieldOfView(view) => ("field-of-view", view),
        Edit::Reach(view) => ("reach", view),
    };
    let id = draft_id(kind, &view.camera);
    ui.data_mut(|data| data.insert_temp(id, NumberDraft::default()));
    ui.ctx().request_repaint();
}

/// Drops unfinished number fields when the map stops accepting owner edits.
pub(super) fn discard_edits(ui: &mut egui::Ui, view: &ViewKey) {
    for kind in ["field-of-view", "reach"] {
        let id = draft_id(kind, &view.camera);
        ui.data_mut(|data| data.remove::<NumberDraft>(id));
    }
}

/// Draws an open field-of-view or reach number field below the camera facts, and returns its edit
/// only when the entered number is within the range the sitemap can store.
pub(super) fn edit_field(
    ui: &mut egui::Ui,
    cx: &Ctx,
    view: &ViewKey,
    pose: &CameraPose,
) -> Option<SitemapMsg> {
    show_field(ui, cx, view, pose, "field-of-view")
        .or_else(|| show_field(ui, cx, view, pose, "reach"))
}

fn show_field(
    ui: &mut egui::Ui,
    cx: &Ctx,
    view: &ViewKey,
    pose: &CameraPose,
    kind: &'static str,
) -> Option<SitemapMsg> {
    let id = draft_id(kind, &view.camera);
    let mut draft = ui.data(|data| data.get_temp::<NumberDraft>(id))?;
    let spec = match kind {
        "field-of-view" => NumberFieldSpec {
            value: pose.hfov_deg.value,
            label: words::field_of_view_input(&cx.name(&view.camera)),
            range: limits(OwnerEdit::CameraHfov),
            make_edit: OwnerEdit::CameraHfov,
            range_words: words::field_of_view_range,
        },
        "reach" => NumberFieldSpec {
            value: crate::sitemap::reach_m(pose),
            label: words::reach_input(&cx.name(&view.camera)),
            range: limits(OwnerEdit::CameraReach),
            make_edit: OwnerEdit::CameraReach,
            range_words: words::reach_range,
        },
        _ => return None,
    };
    if draft.text.is_empty() && !draft.invalid {
        draft.text = num(spec.value);
    }
    let caption = ui.label(spec.label);
    let result = edit::bounded_number(
        ui,
        &mut draft.text,
        ("map2d", kind, &view.camera),
        &caption,
        spec.range.0,
        spec.range.1,
    );
    match result {
        NumberInput::Pending => {
            if draft.invalid {
                ui.colored_label(
                    theme::palette().warning,
                    (spec.range_words)(spec.range.0, spec.range.1),
                );
            }
            ui.data_mut(|data| data.insert_temp(id, draft));
            None
        }
        NumberInput::Cancelled => {
            ui.data_mut(|data| data.remove::<NumberDraft>(id));
            None
        }
        NumberInput::Commit(value) => {
            ui.data_mut(|data| data.remove::<NumberDraft>(id));
            Some(SitemapMsg::Edit(view.clone(), (spec.make_edit)(value)))
        }
        NumberInput::Invalid => {
            draft.invalid = true;
            let message = (spec.range_words)(spec.range.0, spec.range.1);
            ui.colored_label(theme::palette().warning, message);
            ui.data_mut(|data| data.insert_temp(id, draft));
            None
        }
    }
}

fn draft_id(kind: &'static str, key: &camdeck_sitemap::CameraKey) -> egui::Id {
    egui::Id::unique(("map2d", kind, key))
}

/// The range is read through the sitemap's sanitiser, so this UI cannot drift from storage.
fn limits(make_edit: fn(f32) -> OwnerEdit) -> (f32, f32) {
    let min = crate::sitemap::clean_edit(make_edit(-f32::MAX));
    let max = crate::sitemap::clean_edit(make_edit(f32::MAX));
    let value = |edit| match edit {
        Some(OwnerEdit::CameraHfov(value) | OwnerEdit::CameraReach(value)) => value,
        _ => unreachable!("the edit was finite"),
    };
    (value(min), value(max))
}

/// How sure a fact is: Good only when the owner set it, Low when it is `rough`.
fn level(source: Word, rough: bool) -> ConfidenceLabel {
    match source {
        Word::Owner => ConfidenceLabel::Good,
        _ if rough => ConfidenceLabel::Low,
        _ => ConfidenceLabel::Fair,
    }
}

fn source(source: Source) -> Word {
    match source {
        Source::OwnerSet => Word::Owner,
        Source::Default => Word::Default,
        Source::Auto(_) => Word::Auto,
    }
}

fn why(source: Word) -> &'static str {
    match source {
        Word::Owner => words::why_owner(),
        Word::Default => words::why_default(),
        _ => words::why_auto(),
    }
}
