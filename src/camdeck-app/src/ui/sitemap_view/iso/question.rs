//! The inside-or-outside card of the selected camera in the 3D view. The map never asks
//! (ADR-0078 S1): a camera the owner placed shows the answer, with a way to change or clear it;
//! one the app called itself shows that call, with a way to correct it. An answer becomes the
//! owner's mount fact. The call comes from the position, the pictures and the 2D sketch
//! (`camdeck_sitemap::mount`).

use eframe::egui::{self, Role};

use camdeck_sitemap::CameraKey;
use camdeck_sitemap::model::{Mount, Placement, SiteFile};

use super::solid::LOW_CONFIDENCE;
use crate::i18n::map::iso::{self as say, Word};
use crate::sitemap::SitemapMsg;
use crate::state::Msg;
use crate::ui::sitemap_view::panels::button;
use crate::ui::theme::{self, ButtonKind, radius, space};

mod sketch;

pub use sketch::Sketches;

/// The owner's answer for `camera`, if they gave one.
pub fn answer(site: &SiteFile, camera: &CameraKey) -> Option<Word> {
    match site.spatial.as_ref()?.mount_facts.get(camera)? {
        Mount::Indoor => Some(Word::Inside),
        Mount::Outdoor => Some(Word::Outside),
        Mount::OnWall { .. } | Mount::Unknown => None,
    }
}

/// What the app itself calls for `camera`, when it has no owner fact and is sure enough not to
/// doubt it: [`Word::Inside`] or [`Word::Outside`]. `site` is the map as shown.
pub fn estimate(site: &SiteFile, camera: &CameraKey) -> Option<Word> {
    let spatial = site.spatial.as_ref()?;
    if spatial.mount_facts.contains_key(camera) {
        return None;
    }
    let sure = spatial
        .mounts
        .get(camera)
        .is_some_and(|m| m.confidence >= LOW_CONFIDENCE);
    match site.placement(camera) {
        Placement::Inside if sure => Some(Word::Inside),
        Placement::Outside if sure => Some(Word::Outside),
        _ => None,
    }
}

/// The card for a camera the owner already placed: "Gate: you said inside.", with Inside and
/// Outside to change the answer and Clear answer to take it back.
pub fn answered(
    ui: &mut egui::Ui,
    camera: &CameraKey,
    name: &str,
    said: Word,
    msgs: &mut Vec<Msg>,
) {
    frame(ui, &say::answered(name, said), |ui| {
        answers(ui, camera, msgs);
        if button(ui, ButtonKind::Ghost, say::t(Word::ClearAnswer)).clicked() {
            send(msgs, camera, Mount::Unknown);
        }
    });
}

/// The card for a camera the app placed by itself: "Gate: the app estimates outside. Correct it
/// if it is wrong.", with Inside and Outside to say what is true. Either one is the owner's
/// answer from then on.
pub fn estimated(
    ui: &mut egui::Ui,
    camera: &CameraKey,
    name: &str,
    called: Word,
    msgs: &mut Vec<Msg>,
) {
    frame(ui, &say::estimated(name, called), |ui| {
        answers(ui, camera, msgs)
    });
}

/// A card with `text` over a row of buttons, named `text` for a screen reader.
fn frame(ui: &mut egui::Ui, text: &str, buttons: impl FnOnce(&mut egui::Ui)) {
    let p = theme::palette();
    let builder = egui::UiBuilder::new()
        .accessibility_role(Role::Group)
        .accessibility_label(text);
    ui.scope_builder(builder, |ui| {
        egui::Frame::new()
            .fill(p.bg_card)
            .stroke(egui::Stroke::new(1.0, p.border))
            .corner_radius(radius::MD)
            .inner_margin(space::SM)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(text);
                ui.add_space(space::XS);
                ui.horizontal_wrapped(buttons);
            });
    });
}

/// The Inside and Outside buttons.
fn answers(ui: &mut egui::Ui, camera: &CameraKey, msgs: &mut Vec<Msg>) {
    if button(ui, ButtonKind::Primary, say::t(Word::Inside)).clicked() {
        send(msgs, camera, Mount::Indoor);
    }
    if button(ui, ButtonKind::Primary, say::t(Word::Outside)).clicked() {
        send(msgs, camera, Mount::Outdoor);
    }
}

/// Sends the owner's fact; `Mount::Unknown` clears it.
fn send(msgs: &mut Vec<Msg>, camera: &CameraKey, mount: Mount) {
    msgs.push(Msg::Sitemap(SitemapMsg::SetMountFact {
        camera: camera.clone(),
        mount,
    }));
}
