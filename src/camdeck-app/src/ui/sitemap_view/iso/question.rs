//! The one question the 3D view asks (ADR-0068 style): when the build is unsure how a camera is
//! mounted, "Is Gate inside or outside?", with Inside, Outside and Skip. One camera at a time,
//! the least sure first; an answer becomes the owner's mount fact, a skip only hides the question
//! until the app restarts.

use std::collections::BTreeSet;

use eframe::egui;

use camdeck_sitemap::CameraKey;
use camdeck_sitemap::model::{Mount, Placement, SiteFile};

use super::solid::LOW_CONFIDENCE;
use crate::i18n::map::iso::{self as say, Word};
use crate::i18n::{self, Key};
use crate::sitemap::SitemapMsg;
use crate::state::Msg;
use crate::ui::sitemap_view::panels::button;
use crate::ui::theme::{self, ButtonKind, radius, space};

/// The camera to ask about next, if any: one with no owner fact, not skipped, whose mount the
/// build is unsure of, or did not find while its position does not tell either. The least sure
/// comes first.
pub fn next(site: &SiteFile, skipped: &BTreeSet<CameraKey>) -> Option<CameraKey> {
    let spatial = site.spatial.as_ref()?;
    let mut cameras: Vec<&CameraKey> = site.cameras.keys().map(|v| &v.camera).collect();
    cameras.dedup();
    cameras
        .into_iter()
        .filter(|cam| !spatial.mount_facts.contains_key(*cam) && !skipped.contains(*cam))
        .filter_map(|cam| {
            let estimate = spatial.mounts.get(cam);
            let sure = estimate.map_or(0.0, |m| m.confidence);
            // With no mount found, the position against the buildings may already tell.
            let unsure = match estimate {
                Some(m) if m.mount != Mount::Unknown => sure < LOW_CONFIDENCE,
                _ => site.placement(cam) == Placement::Unknown,
            };
            unsure.then_some((sure, cam))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, cam)| cam.clone())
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
    let p = theme::palette();
    egui::Frame::new()
        .fill(p.bg_card)
        .stroke(egui::Stroke::new(1.0, p.border))
        .corner_radius(radius::MD)
        .inner_margin(space::SM)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(say::question(name));
            ui.add_space(space::XS);
            ui.horizontal_wrapped(|ui| {
                let mut answer = |mount| {
                    msgs.push(Msg::Sitemap(SitemapMsg::SetMountFact {
                        camera: camera.clone(),
                        mount,
                    }));
                };
                if button(ui, ButtonKind::Primary, say::t(Word::Inside)).clicked() {
                    answer(Mount::Indoor);
                }
                if button(ui, ButtonKind::Primary, say::t(Word::Outside)).clicked() {
                    answer(Mount::Outdoor);
                }
                if button(ui, ButtonKind::Ghost, i18n::t(Key::Skip)).clicked() {
                    skipped.insert(camera.clone());
                }
            });
        });
}
