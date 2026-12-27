//! The tray beside the map (ADR-0078 S1, M2D-06): the cameras nothing ties to the others yet,
//! each with a short reason. They are not drawn on the map and not lined up in a made-up row.
//! Opening one shows its card, where a known distance links it.

use eframe::egui;

use camdeck_sitemap::model::SiteFile;
use camdeck_sitemap::{CameraKey, ViewKey};

use super::markers::Ctx;
use super::{ViewState, badge, prediction};
use crate::story::PredictionState;

/// The cameras in the tray, in map order, each with the line it shows ("name: reason").
pub fn entries(cx: &Ctx) -> Vec<(ViewKey, String)> {
    cx.site
        .cameras
        .iter()
        .filter_map(|(view, pose)| {
            let why = badge::position(cx.site, &view.camera, pose).err()?;
            Some((
                view.clone(),
                format!("{}: {}", cx.name(&view.camera), why.reason()),
            ))
        })
        .collect()
}

/// Whether `camera` has a row in the tray: the rule of [`entries`].
pub(super) fn has_row(site: &SiteFile, camera: &CameraKey) -> bool {
    let mut views = site.cameras.iter().filter(|(v, _)| v.camera == *camera);
    views.any(|(view, pose)| !badge::linked(site, &view.camera, pose))
}

/// The tray card: nothing when every camera is on the map. One focusable row per camera; Enter or
/// a click opens its card.
pub fn show(ui: &mut egui::Ui, cx: &Ctx, mem: &mut ViewState, prediction_state: &PredictionState) {
    let entries = entries(cx);
    let lines: Vec<String> = entries
        .iter()
        .map(|(view, line)| {
            let labels =
                prediction::tray_labels(prediction_state, &view.camera, |camera| cx.name(camera));
            if labels.is_empty() {
                line.clone()
            } else {
                format!("{line}\n{}", labels.join("\n"))
            }
        })
        .collect();
    if let Some(i) = crate::ui::map::view::cards::tray::show(ui, &lines) {
        mem.selected = Some(entries[i].0.clone());
        ui.ctx().request_repaint();
    }
}
