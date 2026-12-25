//! The owner's edit tools in the side panel: the distance to another camera and the names of
//! blind spots. Every change is a message; nothing here moves
//! a real camera.

use eframe::egui::{self, RichText};

use camdeck_sitemap::CameraKey;

use super::badge;
use super::markers::{Ctx, set_a11y};
use super::panels::heading;
use super::{ViewState, words};
use crate::i18n::{self, Key};
use crate::sitemap::{
    DistanceRefused, MAX_POSITION_M, SitemapMsg, distance_between, distance_edit,
};
use crate::state::Msg;
use crate::ui::copy_button::CopyFeedback;
use crate::ui::story_card::text::fill;
use crate::ui::theme::{self, space};

/// A stored distance this close to the typed one (metres) is the typed one.
const STORED_M: f32 = 0.01;
/// Width of a one-number field, pixels.
const NUMBER_W: f32 = 80.0;

/// What a bounded number field did in this frame.
pub(super) enum NumberInput {
    /// The field is still being edited.
    Pending,
    /// The owner cancelled with Escape.
    Cancelled,
    /// The owner entered a number inside the supplied range.
    Commit(f32),
    /// The field lost focus with a number that cannot be stored.
    Invalid,
}

/// A known distance just typed: for [`crate::ui::copy_button::FEEDBACK_SECS`], while the same
/// two cameras are open and picked, "Saved: 12 m" once the map holds it, or why it was refused.
/// Kept in egui's temporary memory, one per open camera, not in the site.
#[derive(Clone)]
struct DistSaved {
    at: CopyFeedback,
    to: CameraKey,
    /// The metres sent, or why nothing was sent.
    outcome: Result<f32, DistanceRefused>,
}

/// A positive number typed by a person ("4.5" or "4,5"), or `None`.
pub fn parse_positive(text: &str) -> Option<f32> {
    let v = text.trim().replace(',', ".").parse::<f32>().ok()?;
    (v.is_finite() && v > 0.0).then_some(v)
}

/// A one-number field shared by map corrections. It commits on lost focus, lets Escape cancel,
/// and never turns an out-of-range value into a different stored value.
pub(super) fn bounded_number(
    ui: &mut egui::Ui,
    text: &mut String,
    id: impl std::hash::Hash + std::fmt::Debug,
    label: &egui::Response,
    min: f32,
    max: f32,
) -> NumberInput {
    let resp = ui
        .add(
            egui::TextEdit::singleline(text)
                .id_salt(id)
                .desired_width(NUMBER_W),
        )
        .labelled_by(label.id);
    if resp.gained_focus() {
        resp.request_focus();
    }
    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        return NumberInput::Cancelled;
    }
    if !resp.lost_focus() {
        return NumberInput::Pending;
    }
    match parse_positive(text).filter(|n| (min..=max).contains(n)) {
        Some(value) => NumberInput::Commit(value),
        None => NumberInput::Invalid,
    }
}

fn send(msgs: &mut Vec<Msg>, m: SitemapMsg) {
    msgs.push(Msg::Sitemap(m));
}

/// "Known distance to [camera] [metres]": the other camera moves to that distance. When the open
/// camera is in the tray it has no real place, so it is the one that moves and only cameras on
/// the map are offered: a distance is never measured from a made-up position.
pub(super) fn known_distance(
    ui: &mut egui::Ui,
    cx: &Ctx,
    mem: &mut ViewState,
    this: &CameraKey,
    editable: bool,
    msgs: &mut Vec<Msg>,
) {
    let on_map = badge::drawn_at(cx.site, this).is_some();
    let mut others: Vec<(CameraKey, String)> = cx
        .site
        .cameras
        .keys()
        .map(|v| &v.camera)
        .filter(|k| *k != this && (on_map || badge::drawn_at(cx.site, k).is_some()))
        .map(|k| (k.clone(), cx.name(k)))
        .collect();
    others.sort_by(|a, b| a.1.cmp(&b.1));
    others.dedup_by(|a, b| a.0 == b.0);
    if others.is_empty() {
        return;
    }
    if !mem
        .dist_to
        .as_ref()
        .is_some_and(|k| others.iter().any(|o| o.0 == *k))
    {
        mem.dist_to = None;
    }
    ui.add_space(space::SM);
    let name = ui.label(i18n::t(Key::SmDistanceTo));
    let shown = mem
        .dist_to
        .as_ref()
        .and_then(|k| others.iter().find(|o| o.0 == *k))
        .map_or_else(
            || {
                let hint = i18n::map::distance::pick_camera();
                RichText::new(hint).color(theme::palette().text_muted)
            },
            |o| RichText::new(&o.1),
        );
    let combo = ui
        .add_enabled_ui(editable, |ui| {
            egui::ComboBox::from_id_salt("camdeck.sitemap.dist_to")
                .selected_text(shown)
                .show_ui(ui, |ui| {
                    for (key, label) in &others {
                        ui.selectable_value(&mut mem.dist_to, Some(key.clone()), label);
                    }
                })
        })
        .inner;
    combo.response.labelled_by(name.id);
    let Some(other) = mem.dist_to.clone() else {
        return;
    };
    let field = ui.label(i18n::t(Key::SmDistanceField));
    let resp = ui
        .add_enabled(
            editable,
            egui::TextEdit::singleline(&mut mem.dist).desired_width(NUMBER_W),
        )
        .labelled_by(field.id);
    let typed = resp.lost_focus() && !ui.input(|i| i.key_pressed(egui::Key::Escape));
    let saved_id = ui.make_persistent_id(("camdeck.sitemap.dist_saved", this));
    let now = ui.input(|i| i.time);
    if typed && let Some(metres) = parse_positive(&mem.dist) {
        let (a, b) = if on_map {
            (this, &other)
        } else {
            (&other, this)
        };
        let outcome = distance_edit(cx.site, a, b, metres).map(|_| metres);
        if outcome.is_ok() {
            let (a, b) = (a.clone(), b.clone());
            send(msgs, SitemapMsg::SetKnownDistance { a, b, metres });
            mem.dist.clear();
            // The next frame reads the distance back from the map.
            ui.ctx().request_repaint();
        }
        let mut at = CopyFeedback::default();
        at.click(now);
        let saved = DistSaved {
            at,
            to: other.clone(),
            outcome,
        };
        ui.data_mut(|d| d.insert_temp(saved_id, saved));
    }
    let saved = ui.data(|d| d.get_temp::<DistSaved>(saved_id));
    if let Some(saved) = saved.filter(|s| s.to == other)
        && let Some(left) = saved.at.remaining(now)
    {
        // egui does not repaint an idle window; this hides the line when its time is up.
        ui.ctx().request_repaint_after(left);
        distance_line(ui, cx, this, &other, saved.outcome);
    }
}

/// A sent distance shows as "Saved" with the distance read back from the map, once the map holds
/// it; a refused one says why.
fn distance_line(
    ui: &mut egui::Ui,
    cx: &Ctx,
    this: &CameraKey,
    other: &CameraKey,
    outcome: Result<f32, DistanceRefused>,
) {
    let p = theme::palette();
    let (line, colour) = match outcome {
        Ok(metres) => {
            let stored =
                distance_between(cx.site, this, other).filter(|d| (d - metres).abs() <= STORED_M);
            // Not in the map (read-only, or the change was dropped): never claim it was saved.
            let Some(d) = stored else { return };
            (i18n::map::distance::saved(&words::num(d)), p.success)
        }
        Err(DistanceRefused::TooFar) => {
            let reach = words::num(MAX_POSITION_M);
            (i18n::map::distance::not_saved(Some(&reach)), p.warning)
        }
        Err(_) => (i18n::map::distance::not_saved(None), p.warning),
    };
    ui.label(RichText::new(line).size(theme::text::CAPTION).color(colour));
}

/// The blind spots: a name field for each, so "the gap behind the shed" can be said out loud.
pub fn blind_spots(ui: &mut egui::Ui, cx: &Ctx, mem: &mut ViewState, msgs: &mut Vec<Msg>) {
    let p = theme::palette();
    heading(ui, i18n::t(Key::SmBlindSpots));
    if cx.site.blind_spots.is_empty() {
        ui.label(RichText::new(i18n::t(Key::SmNoBlindSpots)).color(p.text_muted));
        return;
    }
    let editable = cx.editable();
    for (i, entry) in cx.site.blind_spots.iter().enumerate() {
        let n = i + 1;
        let on = mem.spot == Some(entry.key);
        let title = RichText::new(words::blind_name(entry, n))
            .font(theme::font_semibold(theme::text::BODY_SM));
        ui.label(if on { title.color(p.accent) } else { title });
        let area = words::num(entry.spot.area_m2);
        ui.label(
            RichText::new(fill(Key::SmBlindDesc, &[("area", &area)]))
                .size(theme::text::CAPTION)
                .color(p.text_muted),
        );
        let buf = mem
            .names
            .entry(entry.key)
            .or_insert_with(|| entry.name.clone().unwrap_or_default());
        let resp = ui.add_enabled(
            editable,
            egui::TextEdit::singleline(buf)
                .id_salt(("map2d", "spot-name", entry.key))
                .hint_text(i18n::t(Key::SmBlindNameHint))
                .desired_width(ui.available_width()),
        );
        let label = fill(Key::SmBlindNameA11y, &[("n", &n.to_string())]);
        set_a11y(ui, &resp, egui::Role::TextInput, &label, None);
        let typed = (resp.lost_focus() && !ui.input(|i| i.key_pressed(egui::Key::Escape)))
            .then(|| buf.trim().to_owned());
        if let Some(name) = typed
            && name != entry.name.as_deref().unwrap_or_default().trim()
        {
            send(
                msgs,
                SitemapMsg::RenameBlindSpot {
                    key: entry.key,
                    name: (!name.is_empty()).then_some(name),
                },
            );
        }
        if !resp.has_focus() {
            mem.names.remove(&entry.key);
        }
        ui.add_space(space::SM);
    }
}
