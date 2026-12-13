//! The one question the 3D view asks (ADR-0068 style): when the build is unsure how a camera is
//! mounted, "Is Gate inside or outside?", with Inside, Outside and Skip. One camera at a time,
//! the least sure first; an answer becomes the owner's mount fact, a skip only hides the question
//! until the app restarts. A camera already answered shows the answer instead, with a way to
//! change or clear it; one the app called itself shows that call, with a way to correct it.
//! The call comes from the position, the pictures and the 2D sketch (`camdeck_sitemap::mount`).

use std::collections::BTreeSet;

use eframe::egui::{self, Role};

use camdeck_sitemap::CameraKey;
use camdeck_sitemap::model::{Mount, Placement, SiteFile};

use super::solid::LOW_CONFIDENCE;
use crate::i18n::map::iso::{self as say, Word};
use crate::i18n::{self, Key};
use crate::sitemap::SitemapMsg;
use crate::state::Msg;
use crate::ui::sitemap_view::panels::button;
use crate::ui::theme::{self, ButtonKind, radius, space};

mod sketch;

pub use sketch::cues;

/// The cameras worth asking about, least sure first: those with no owner fact whose mount the
/// app cannot call with enough confidence. `site` is the map as shown, with the estimates from
/// the position, the pictures and the sketch already in it (`mount::apply_sketch`). There is
/// nothing to ask on a map without a closed building, since inside and outside mean nothing
/// there.
pub fn candidates(site: &SiteFile) -> Vec<CameraKey> {
    let Some(spatial) = site.spatial.as_ref() else {
        return Vec::new();
    };
    if !spatial.structures_in_effect().any(|s| s.is_closed()) {
        return Vec::new();
    }
    let mut cameras: Vec<&CameraKey> = site.cameras.keys().map(|v| &v.camera).collect();
    cameras.dedup();
    let mut asks: Vec<(f32, CameraKey)> = cameras
        .into_iter()
        .filter(|cam| !spatial.mount_facts.contains_key(*cam))
        .filter_map(|cam| {
            let sure = match spatial.mounts.get(cam) {
                Some(m) if m.mount != Mount::Unknown => m.confidence,
                _ => 0.0,
            };
            (sure < LOW_CONFIDENCE).then(|| (sure, cam.clone()))
        })
        .collect();
    asks.sort_by(|a, b| a.0.total_cmp(&b.0));
    asks.into_iter().map(|(_, cam)| cam).collect()
}

/// The camera to ask about next: the first of `asks` not skipped.
pub fn next<'a>(asks: &'a [CameraKey], skipped: &BTreeSet<CameraKey>) -> Option<&'a CameraKey> {
    asks.iter().find(|cam| !skipped.contains(*cam))
}

/// Forgets the skips of cameras no longer on the map, so a camera that comes back (or a new one
/// under an old key) is asked again.
pub fn forget_gone(skipped: &mut BTreeSet<CameraKey>, site: &SiteFile) {
    skipped.retain(|cam| site.cameras.keys().any(|v| &v.camera == cam));
}

/// The owner's answer for `camera`, if they gave one.
pub fn answer(site: &SiteFile, camera: &CameraKey) -> Option<Word> {
    match site.spatial.as_ref()?.mount_facts.get(camera)? {
        Mount::Indoor => Some(Word::Inside),
        Mount::Outdoor => Some(Word::Outside),
        Mount::OnWall { .. } | Mount::Unknown => None,
    }
}

/// What the app itself calls for `camera`, when it has no owner fact and is sure enough not to
/// ask: [`Word::Inside`] or [`Word::Outside`]. `site` is the map as shown.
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

/// The question card for `camera` (named `name`): Inside and Outside send the owner's fact,
/// Skip adds the camera to `skipped`.
pub fn card(
    ui: &mut egui::Ui,
    camera: &CameraKey,
    name: &str,
    skipped: &mut BTreeSet<CameraKey>,
    msgs: &mut Vec<Msg>,
) {
    frame(ui, &say::question(name), |ui| {
        answers(ui, camera, msgs);
        if button(ui, ButtonKind::Ghost, i18n::t(Key::Skip)).clicked() {
            skipped.insert(camera.clone());
        }
    });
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
