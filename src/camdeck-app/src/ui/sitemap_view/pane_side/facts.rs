//! The open camera's card: what the map holds about it (where it stands, the way it looks, how
//! wide and how far it sees, how far it turns, inside or outside), each with the taps that work,
//! then the area it is in and a known distance to another camera.

use camdeck_geo::ConfidenceLabel;
use camdeck_sitemap::model::{Mount, OwnerEdit, Placement};
use camdeck_sitemap::pose::CameraPose;
use camdeck_sitemap::{CameraKey, ViewKey};
use eframe::egui;

use super::super::badge::{self, Badge};
use super::super::camera_number::Tap;
use super::super::markers::Ctx;
use super::super::place::{self, start_heading};
use super::super::words::num;
use super::super::{ViewState, camera_number, edit, place_label, turn_range};
use super::aim;
use crate::i18n::map::badge::{self as say, Word};
use crate::i18n::map::map2d_sweep;
use crate::sitemap::SitemapMsg;
use crate::state::Msg;
use crate::ui::map::view::cards::camera::{self, Action, Chips, Fact};

#[path = "help.rs"]
mod help;

/// What a tap on a fact does.
pub(super) enum Effect {
    Send(SitemapMsg),
    /// Open the inline number field for a fact on the next frame.
    Edit(camera_number::Edit),
    /// Put the camera's dot under the pointer so the next click moves it.
    Move(ViewKey),
    /// Point the way the camera looks on the map.
    Aim(ViewKey),
    /// Open the correction popover at the camera with this side picked.
    Correct(CameraKey, Mount),
}

/// One fact and what each of its taps does, in the same order.
pub(super) type Row = (Fact, Vec<Effect>);

/// Draws the card of the open camera.
pub(super) fn card(ui: &mut egui::Ui, cx: &Ctx, mem: &mut ViewState, msgs: &mut Vec<Msg>) {
    let Some((view, pose)) = open_camera(cx, mem) else {
        return;
    };
    let editable = cx.editable();
    // A camera in the tray has no place to confirm; its card offers the known distance and help.
    let rows: Vec<Row> = match badge::position(cx.site, &view.camera, pose) {
        Ok(b) => std::iter::once(position(cx, view, &b))
            .chain(aim::heading(cx, view, pose))
            .chain([aim::field_of_view(cx, view, pose)])
            .chain([aim::reach(cx, view, pose)])
            .chain(turning(cx, &view.camera))
            .chain([place(cx, &view.camera)])
            .collect(),
        Err(_) => Vec::new(),
    };
    let low = |(fact, _): &Row| {
        let badge = fact.badge.as_ref();
        badge.is_some_and(|b| b.level == ConfidenceLabel::Low)
    };
    let needs_help = rows.is_empty() || rows.iter().any(low);
    let (facts, effects): (Vec<Fact>, Vec<Vec<Effect>>) = rows.into_iter().unzip();
    let tapped = camera::show(
        ui,
        &title(cx, &view.camera),
        &facts,
        editable,
        |ui, action| {
            let tap = action.and_then(|(f, a)| effects.get(f)?.get(a)).map(tap);
            if let Some(edit) = camera_number::show(ui, cx, mem, view, tap) {
                msgs.push(Msg::Sitemap(edit));
            }
            if needs_help {
                help::show(ui, cx, mem, view, msgs);
            }
            // On a narrow window the pickers shorten their words instead of widening the column
            // (which would push every card below past the window).
            let half = ui.available_width() / 2.0;
            let spacing = ui.spacing_mut();
            spacing.combo_width = spacing.combo_width.min(half);
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
            crate::ui::map::side::show(ui, cx.state, &[], Some(&view.camera), msgs);
            edit::known_distance(ui, cx, mem, &view.camera, editable, msgs);
        },
    );
    let effect = tapped.and_then(|(f, a, button)| {
        effects
            .into_iter()
            .nth(f)?
            .into_iter()
            .nth(a)
            .map(|effect| (effect, button))
    });
    match effect {
        Some((Effect::Send(m), _)) => msgs.push(Msg::Sitemap(m)),
        Some((Effect::Edit(edit), button)) => {
            place::end_for_number_editor(ui.ctx(), mem);
            camera_number::begin(ui.ctx(), mem, edit, button);
        }
        Some((Effect::Move(v), _)) => mem.focus_camera = Some(v),
        Some((Effect::Aim(v), _)) => {
            let back = ui.memory(|m| m.focused()).unwrap_or(ui.scope_id());
            start_heading(ui.ctx(), cx, mem, &v, back);
        }
        Some((Effect::Correct(c, m), _)) => mem.correct.open(c, m, ui.memory(|m| m.focused())),
        None => {}
    }
}

/// What `effect` means to an open number editor.
fn tap(effect: &Effect) -> Tap {
    match effect {
        Effect::Send(SitemapMsg::Edit(_, OwnerEdit::CameraHfov(_))) => {
            Tap::Confirm(camera_number::Fact::FieldOfView)
        }
        Effect::Send(SitemapMsg::Edit(_, OwnerEdit::CameraReach(_))) => {
            Tap::Confirm(camera_number::Fact::Reach)
        }
        Effect::Edit(edit) => Tap::Change(edit.fact),
        _ => Tap::Other,
    }
}

/// The card's title: the camera's name, with "PTZ" after it when the camera can turn.
fn title(cx: &Ctx, camera: &CameraKey) -> String {
    let name = cx.name(camera);
    if cx.turns(camera) {
        format!("{name} · PTZ")
    } else {
        name
    }
}

/// The camera whose cards are open: the selected one, else the first on the map.
pub(super) fn open_camera<'a>(
    cx: &Ctx<'a>,
    mem: &ViewState,
) -> Option<(&'a ViewKey, &'a CameraPose)> {
    let cameras = &cx.site.cameras;
    let selected = mem.selected.as_ref();
    selected
        .and_then(|view| cameras.get_key_value(view))
        .or_else(|| cameras.iter().next())
}

/// "Position: 0.7 ; 5.3 m · Fair · Auto" (no metres while the scale is too rough), why, and
/// Confirm (keep it as the owner's) or Change (move the dot).
fn position(cx: &Ctx, view: &ViewKey, b: &Badge) -> Row {
    let name = cx.name(&view.camera);
    let xy = cx.site.cameras[view].xy.value;
    let mut actions = Vec::new();
    let mut effects = Vec::new();
    if b.source != Word::Owner {
        actions.push(action(Word::Confirm, say::confirm_position(&name)));
        let edit = SitemapMsg::Edit(view.clone(), OwnerEdit::CameraPosition(xy));
        effects.push(Effect::Send(edit));
    }
    actions.push(action(Word::Change, say::change_position(&name)));
    effects.push(Effect::Move(view.clone()));
    let metres = (cx.site.scale.label() != ConfidenceLabel::Low)
        .then(|| format!("{} ; {} m", num(xy[0]), num(xy[1])));
    let badge = Some((b.level, Some(b.source)));
    let mut fact = fact(say::t(Word::Position), metres, badge, &b.why);
    fact.actions = actions;
    (fact, effects)
}

/// "Turning range: about 180° · Fair · Auto" for a PTZ camera, or that it is unknown when the map
/// draws no wedge for it.
fn turning(cx: &Ctx, camera: &CameraKey) -> Option<Row> {
    if !cx.turns(camera) {
        return None;
    }
    let (value, badge, why) = match turn_range::known(cx.site, camera) {
        Some(range) => (
            map2d_sweep::about((range.span_deg() / 10.0).round() as u32 * 10),
            Some((range.label(), Some(Word::Auto))),
            map2d_sweep::why_range(),
        ),
        None => (
            map2d_sweep::range_unknown().to_owned(),
            None,
            map2d_sweep::why_range_unknown(),
        ),
    };
    let fact = fact(map2d_sweep::turning_range(), Some(value), badge, why);
    Some((fact, Vec::new()))
}

/// "Indoor / outdoor: Outside · Fair · Auto", why, and the taps: Confirm or Change a guess,
/// Change the owner's answer, or Inside and Outside when nobody can tell.
fn place(cx: &Ctx, camera: &CameraKey) -> Row {
    let place = cx.place(camera);
    let name = cx.name(camera);
    let where_ = place_label::word(&place);
    let value = Some(where_.to_owned());
    let label = say::t(Word::Place);
    let set = |mount| {
        Effect::Send(SitemapMsg::SetMountFact {
            camera: camera.clone(),
            mount,
        })
    };
    let mut actions = Vec::new();
    let mut effects = Vec::new();
    let Some(b) = place_label::badge(&place) else {
        for (side, mount) in [
            (Placement::Inside, Mount::Indoor),
            (Placement::Outside, Mount::Outdoor),
        ] {
            let side = place_label::side_word(side);
            actions.push(Action {
                text: side.to_owned(),
                a11y: say::confirm_place(&name, side),
            });
            effects.push(set(mount));
        }
        let mut fact = fact(label, value, None, say::t(Word::WhyUnsure));
        fact.actions = actions;
        return (fact, effects);
    };
    let (this, other, other_side) = match place.side {
        Placement::Inside => (Mount::Indoor, Mount::Outdoor, Placement::Outside),
        _ => (Mount::Outdoor, Mount::Indoor, Placement::Inside),
    };
    if !place_label::owner_said(&place) {
        actions.push(action(Word::Confirm, say::confirm_place(&name, where_)));
        effects.push(set(this));
    }
    let other_word = place_label::side_word(other_side);
    actions.push(action(Word::Change, say::change_place(&name, other_word)));
    effects.push(Effect::Correct(camera.clone(), other));
    let mut fact = fact(label, value, Some((b.level, Some(b.source))), &b.why);
    fact.actions = actions;
    (fact, effects)
}

/// A row with no taps yet, named "label: value · level · source" for a screen reader, without the
/// parts that are missing.
pub(super) fn fact(
    label: &str,
    value: Option<String>,
    badge: Option<(ConfidenceLabel, Option<Word>)>,
    why: &str,
) -> Fact {
    let badge = badge.map(|(level, source)| Chips {
        level,
        sureness: badge::sureness(level, source),
        source: source.map(|s| say::t(s).to_owned()),
    });
    let sureness = badge.as_ref().map(|b| b.sureness.as_str());
    let source = badge.as_ref().and_then(|b| b.source.as_deref());
    let parts: Vec<&str> = value
        .as_deref()
        .into_iter()
        .chain(sureness)
        .chain(source)
        .collect();
    let a11y = format!("{label}: {}", parts.join(" · "));
    Fact {
        label: label.to_owned(),
        value,
        badge,
        a11y,
        why: why.to_owned(),
        actions: Vec::new(),
    }
}

/// A tap that reads `word` and is named `a11y` for a screen reader.
pub(super) fn action(word: Word, a11y: String) -> Action {
    Action {
        text: say::t(word).to_owned(),
        a11y,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_move_action_is_other_to_an_open_number_editor() {
        let effect = Effect::Move(ViewKey {
            camera: CameraKey("synthetic-cam".to_owned()),
            view: camdeck_sitemap::View::Home,
        });
        assert_eq!(format!("{:?}", tap(&effect)), "Other");
    }
}
