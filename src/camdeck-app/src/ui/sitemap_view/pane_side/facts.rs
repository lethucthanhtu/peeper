//! The open camera's card: what the map holds about it (where it stands, inside or outside), each
//! with Confirm or Change, then the area it is in and a known distance to another camera.

use camdeck_sitemap::model::{Mount, OwnerEdit, Placement};
use camdeck_sitemap::{CameraKey, ViewKey};
use eframe::egui;

use super::super::badge::{self, Badge};
use super::super::markers::Ctx;
use super::super::{ViewState, edit, place_label};
use crate::i18n::map::badge::{self as say, Word};
use crate::sitemap::SitemapMsg;
use crate::state::Msg;
use crate::ui::map::view::cards::camera::{self, Action, Fact};

/// What a tap on a fact does.
enum Effect {
    Send(SitemapMsg),
    /// Put the camera's dot under the pointer so the next click moves it.
    Move(ViewKey),
    /// Open the correction popover at the camera with this side picked.
    Correct(CameraKey, Mount),
}

/// One fact and what each of its taps does, in the same order.
type Row = (Fact, Vec<Effect>);

/// Draws the card of the open camera: the selected one, else the first on the map.
pub(super) fn card(ui: &mut egui::Ui, cx: &Ctx, mem: &mut ViewState, msgs: &mut Vec<Msg>) {
    let Some(view) = open_view(cx, mem) else {
        return;
    };
    let Some(pose) = cx.site.cameras.get(&view) else {
        return;
    };
    let editable = !cx.state.sitemap.read_only;
    // A camera in the tray has no place to confirm; its card offers only the known distance.
    let rows: Vec<Row> = match badge::position(cx.site, &view.camera, pose) {
        Ok(b) => vec![position(cx, &view, &b), place(cx, &view.camera)],
        Err(_) => Vec::new(),
    };
    let (facts, effects): (Vec<Fact>, Vec<Vec<Effect>>) = rows.into_iter().unzip();
    let tapped = camera::show(ui, &cx.name(&view.camera), &facts, editable, |ui| {
        // On a narrow window the pickers shorten their words instead of widening the column
        // (which would push every card below past the window).
        let half = ui.available_width() / 2.0;
        let spacing = ui.spacing_mut();
        spacing.combo_width = spacing.combo_width.min(half);
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
        crate::ui::map::side::show(ui, cx.state, &[], Some(&view.camera), msgs);
        edit::known_distance(ui, cx, mem, &view.camera, editable, msgs);
    });
    let effect = tapped.and_then(|(f, a)| effects.into_iter().nth(f)?.into_iter().nth(a));
    match effect {
        Some(Effect::Send(m)) => msgs.push(Msg::Sitemap(m)),
        Some(Effect::Move(v)) => mem.focus_camera = Some(v),
        Some(Effect::Correct(c, m)) => mem.correct.open(c, m, ui.memory(|m| m.focused())),
        None => {}
    }
}

fn open_view(cx: &Ctx, mem: &ViewState) -> Option<ViewKey> {
    mem.selected
        .clone()
        .filter(|v| cx.site.cameras.contains_key(v))
        .or_else(|| cx.site.cameras.keys().next().cloned())
}

/// "Position: Fair · Auto", why, and Confirm (keep it as the owner's) or Change (move the dot).
fn position(cx: &Ctx, view: &ViewKey, b: &Badge) -> Row {
    let name = cx.name(&view.camera);
    let mut actions = Vec::new();
    let mut effects = Vec::new();
    if b.source != Word::Owner {
        actions.push(action(Word::Confirm, say::confirm_position(&name)));
        let xy = cx.site.cameras[view].xy.value;
        let edit = SitemapMsg::Edit(view.clone(), OwnerEdit::CameraPosition(xy));
        effects.push(Effect::Send(edit));
    }
    actions.push(action(Word::Change, say::change_position(&name)));
    effects.push(Effect::Move(view.clone()));
    let label = say::t(Word::Position);
    let fact = Fact {
        label: label.to_owned(),
        value: None,
        badge: Some((b.level, say::t(b.source).to_owned())),
        a11y: format!("{label}: {}", b.text()),
        why: b.why.clone(),
        actions,
    };
    (fact, effects)
}

/// "Inside or outside: Outside · Fair · Auto", why, and the taps: Confirm or Change a guess,
/// Change the owner's answer, or Inside and Outside when nobody can tell.
fn place(cx: &Ctx, camera: &CameraKey) -> Row {
    let place = cx.place(camera);
    let name = cx.name(camera);
    let where_ = place_label::word(&place);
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
            let word = place_label::side_word(side);
            actions.push(Action {
                text: word.to_owned(),
                a11y: say::confirm_place(&name, word),
            });
            effects.push(set(mount));
        }
        let fact = Fact {
            label: label.to_owned(),
            value: Some(where_.to_owned()),
            badge: None,
            a11y: format!("{label}: {where_}"),
            why: say::t(Word::WhyUnsure).to_owned(),
            actions,
        };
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
    let fact = Fact {
        label: label.to_owned(),
        value: Some(where_.to_owned()),
        badge: Some((b.level, say::t(b.source).to_owned())),
        a11y: format!("{label}: {where_} · {}", b.text()),
        why: b.why.clone(),
        actions,
    };
    (fact, effects)
}

fn action(word: Word, a11y: String) -> Action {
    Action {
        text: say::t(word).to_owned(),
        a11y,
    }
}
