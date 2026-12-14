//! The canvas half of the built Map screen: the Flat / 3D toggle and the map itself.

use eframe::egui;

use super::{ViewState, iso, markers};
use crate::state::Msg;
use crate::story::site::Site;

/// Draws the canvas pane.
pub(super) fn show(
    ui: &mut egui::Ui,
    cx: &markers::Ctx<'_>,
    mem: &mut ViewState,
    stories: &Site,
) -> Vec<Msg> {
    let mut msgs = Vec::new();
    iso::toggle(ui, &mut mem.iso);
    if mem.iso.on {
        iso::canvas(ui, cx, mem);
    } else {
        msgs.extend(markers::canvas(ui, cx, mem, stories));
    }
    msgs
}
