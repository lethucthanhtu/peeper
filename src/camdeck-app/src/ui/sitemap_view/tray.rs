//! The tray beside the map (ADR-0078 S1, M2D-06): the cameras nothing ties to the others yet,
//! each with a short reason. They are not drawn on the map and not lined up in a made-up row.
//! Opening one shows its editor, where a known distance links it.

use eframe::egui;

use camdeck_sitemap::ViewKey;

use super::markers::{Ctx, set_a11y};
use super::panels::{heading, note};
use super::{ViewState, badge};
use crate::i18n::map::badge::{self as say, Word};
use crate::ui::theme::{self, ButtonKind};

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

/// The tray: nothing when every camera is on the map. One focusable entry per camera; Enter or
/// a click opens its editor.
pub fn show(ui: &mut egui::Ui, cx: &Ctx, mem: &mut ViewState) {
    let entries = entries(cx);
    if entries.is_empty() {
        return;
    }
    heading(ui, say::t(Word::Tray));
    for (view, line) in entries {
        let resp = theme::add_button(ui, ButtonKind::Secondary, &line, true);
        set_a11y(
            ui,
            &resp,
            egui::Role::Button,
            &line,
            Some(say::t(Word::TrayHint)),
        );
        let resp = resp.on_hover_text(say::t(Word::TrayHint));
        if resp.clicked() {
            mem.selected = Some(view);
        }
    }
    note(ui, say::t(Word::TrayHint));
}
