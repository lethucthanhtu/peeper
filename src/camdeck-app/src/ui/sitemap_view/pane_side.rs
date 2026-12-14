//! The side half of the built Map screen: the cameras not on the map yet, then the camera editor.

use eframe::egui;

use super::{ViewState, markers, panels, tray};
use crate::state::Msg;
use crate::story::site::Site;

/// Draws the side pane.
pub(super) fn show(
    ui: &mut egui::Ui,
    cx: &markers::Ctx<'_>,
    mem: &mut ViewState,
    stories: &Site,
    msgs: &mut Vec<Msg>,
) {
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            tray::show(ui, cx, mem);
            panels::side(ui, cx, mem, stories, msgs);
        });
}
