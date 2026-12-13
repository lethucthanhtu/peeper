//! The owner's edit tools in the side panel: the open camera's height and heading, the distance
//! to another camera, and the names of blind spots. Every change is a message; nothing here moves
//! a real camera.

use eframe::egui::{self, RichText};

use camdeck_sitemap::build::wrap_deg;
use camdeck_sitemap::model::OwnerEdit;
use camdeck_sitemap::{CameraKey, ViewKey};

use super::facing;
use super::markers::{Ctx, set_a11y};
use super::panels::heading;
use super::{ViewState, words};
use crate::i18n::{self, Key};
use crate::sitemap::SitemapMsg;
use crate::state::Msg;
use crate::ui::copy_button::CopyFeedback;
use crate::ui::story_card::text::fill;
use crate::ui::theme::{self, space};

/// Typed values that differ by less than this from the shown one are not a change.
const SAME: f32 = 1e-3;
/// Width of a one-number field, pixels.
const NUMBER_W: f32 = 80.0;

/// A known distance just stored: "Saved: 12 m" shows for
/// [`crate::ui::copy_button::FEEDBACK_SECS`] while the same two cameras are open and picked. Kept
/// in egui's temporary memory, one per open camera, not in the site.
#[derive(Clone)]
struct DistSaved {
    at: CopyFeedback,
    to: CameraKey,
    metres: f32,
}

/// A positive number typed by a person ("4.5" or "4,5"), or `None`.
pub fn parse_positive(text: &str) -> Option<f32> {
    let v = text.trim().replace(',', ".").parse::<f32>().ok()?;
    (v.is_finite() && v > 0.0).then_some(v)
}

/// A heading typed in degrees, folded into 0..360, or `None`.
pub(super) fn parse_degrees(text: &str) -> Option<f32> {
    let v = text.trim().replace(',', ".").parse::<f32>().ok()?;
    v.is_finite().then(|| wrap_deg(v))
}

fn send(msgs: &mut Vec<Msg>, m: SitemapMsg) {
    msgs.push(Msg::Sitemap(m));
}

/// The camera view whose editor is open: the selected one, else the first on the map.
fn open_view(cx: &Ctx, mem: &ViewState) -> Option<ViewKey> {
    mem.selected
        .clone()
        .filter(|v| cx.site.cameras.contains_key(v))
        .or_else(|| cx.site.cameras.keys().next().cloned())
}

/// A one-line field of one number, named by the label `name`. The buffer shows `shown` while the
/// field is not in use. Comes back with the text typed when the field loses focus without Escape,
/// and whether it has focus now.
pub(super) fn text_field(
    ui: &mut egui::Ui,
    name: egui::Id,
    buf: &mut String,
    shown: &str,
    editable: bool,
) -> (Option<String>, bool) {
    let resp = ui
        .add_enabled(
            editable,
            egui::TextEdit::singleline(buf).desired_width(NUMBER_W),
        )
        .labelled_by(name);
    let typed =
        (resp.lost_focus() && !ui.input(|i| i.key_pressed(egui::Key::Escape))).then(|| buf.clone());
    let focused = resp.has_focus();
    if !focused && buf != shown {
        shown.clone_into(buf);
    }
    (typed, focused)
}

/// A labelled field of one positive number that shows `current` until it is used.
fn number_field(
    ui: &mut egui::Ui,
    label: &str,
    buf: &mut String,
    current: f32,
    editable: bool,
) -> Option<String> {
    let name = ui.label(label);
    let (typed, _) = text_field(ui, name.id, buf, &words::num(current), editable);
    typed.filter(|t| parse_positive(t).is_some())
}

/// The open camera: how sure its height and heading are, and fields to set them.
pub fn camera(ui: &mut egui::Ui, cx: &Ctx, mem: &mut ViewState, msgs: &mut Vec<Msg>) {
    let Some(view) = open_view(cx, mem) else {
        return;
    };
    let Some(pose) = cx.site.cameras.get(&view) else {
        return;
    };
    let editable = !cx.state.sitemap.read_only;
    heading(
        ui,
        &fill(Key::SmEdit, &[("camera", &cx.name(&view.camera))]),
    );
    ui.label(words::height_line(&pose.height_m));
    if let Some(text) = number_field(
        ui,
        i18n::t(Key::SmHeightField),
        &mut mem.height,
        pose.height_m.value,
        editable,
    ) && let Some(v) = parse_positive(&text)
        && (v - pose.height_m.value).abs() > SAME
    {
        send(
            msgs,
            SitemapMsg::Edit(view.clone(), OwnerEdit::CameraHeight(v)),
        );
    }
    ui.add_space(space::XS);
    ui.label(words::heading_line(&pose.yaw_deg));
    if let Some(change) = facing::field(ui, &mut mem.yaw, pose.yaw_deg.value, editable) {
        send(msgs, SitemapMsg::Edit(view.clone(), change));
    }
    known_distance(ui, cx, mem, &view.camera, editable, msgs);
}

/// "Known distance to [camera] [metres]": the other camera moves to that distance.
fn known_distance(
    ui: &mut egui::Ui,
    cx: &Ctx,
    mem: &mut ViewState,
    this: &CameraKey,
    editable: bool,
    msgs: &mut Vec<Msg>,
) {
    let mut others: Vec<(CameraKey, String)> = cx
        .site
        .cameras
        .keys()
        .map(|v| &v.camera)
        .filter(|k| *k != this)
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
        send(
            msgs,
            SitemapMsg::SetKnownDistance {
                a: this.clone(),
                b: other.clone(),
                metres,
            },
        );
        mem.dist.clear();
        let mut at = CopyFeedback::default();
        at.click(now);
        let saved = DistSaved {
            at,
            to: other.clone(),
            metres,
        };
        ui.data_mut(|d| d.insert_temp(saved_id, saved));
    }
    let saved = ui.data(|d| d.get_temp::<DistSaved>(saved_id));
    if let Some(saved) = saved.filter(|s| s.to == other)
        && let Some(left) = saved.at.remaining(now)
    {
        let line = i18n::map::distance::saved(&words::num(saved.metres));
        ui.label(
            RichText::new(line)
                .size(theme::text::CAPTION)
                .color(theme::palette().success),
        );
        // egui does not repaint an idle window; this hides the line when its time is up.
        ui.ctx().request_repaint_after(left);
    }
}

/// The blind spots: a name field for each, so "the gap behind the shed" can be said out loud.
pub fn blind_spots(ui: &mut egui::Ui, cx: &Ctx, mem: &mut ViewState, msgs: &mut Vec<Msg>) {
    let p = theme::palette();
    heading(ui, i18n::t(Key::SmBlindSpots));
    if cx.site.blind_spots.is_empty() {
        ui.label(RichText::new(i18n::t(Key::SmNoBlindSpots)).color(p.text_muted));
        return;
    }
    let editable = !cx.state.sitemap.read_only;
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
