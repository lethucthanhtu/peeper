//! The canvas half of the built Map screen: the framed map.

use eframe::egui;

use super::{ViewState, markers};
use crate::state::Msg;
use crate::story::PredictionState;
use crate::story::site::Site;

/// Draws the framed map and returns what the owner did on it.
pub(super) fn show(
    ui: &mut egui::Ui,
    cx: &markers::Ctx<'_>,
    mem: &mut ViewState,
    stories: &Site,
    prediction: &PredictionState,
) -> Vec<Msg> {
    let area = ui.available_rect_before_wrap();
    let mut msgs = markers::canvas(ui, cx, mem, stories, prediction);
    if cx.editable() {
        msgs.extend(mem.correct.show(ui, area, cx.site, &|k| cx.name(k)));
    }
    msgs
}
