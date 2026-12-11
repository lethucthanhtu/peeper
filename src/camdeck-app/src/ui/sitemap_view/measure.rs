//! "Measure turning range" in the map's side panel (ADR-0074).
//!
//! One line per PTZ camera on the map: what is known of its pan range, or a hint that it is not
//! measured yet (so its facing mark is a guess), with the button that asks first. The question
//! says the camera will turn to both ends and come back, and that its recording may show it.
//! While a camera is measured its line says where it is, with Cancel; the last result stays in
//! plain words. The view never moves a camera: it only sends [`MeasureMsg`].

use std::time::Duration;

use eframe::egui;

use camdeck_core::ids::DeviceId;

use super::ViewState;
use super::markers::Ctx;
use super::panels::{button, note};
use crate::i18n::map::pan_range as text;
use crate::i18n::{self, Key};
use crate::state::pan_measure::{MeasureMsg, Outcome};
use crate::state::{AppState, Msg};
use crate::ui::TileSource;
use crate::ui::confirm::{confirm, polite};
use crate::ui::theme::{self, ButtonKind, radius, space};

/// How often the panel redraws while a camera is measured, so its line follows the phases.
const MEASURE_REPAINT: Duration = Duration::from_millis(500);

/// The cameras that can turn on their own, in list order.
pub(super) fn ptz_cameras(state: &AppState, tiles: &dyn TileSource) -> Vec<DeviceId> {
    state
        .canonical_cameras()
        .into_iter()
        .filter(|id| {
            tiles
                .capabilities(id)
                .and_then(|c| c.ptz)
                .is_some_and(|p| p.continuous)
        })
        .collect()
}

/// The range lines, the button and its question, the progress and the last result.
pub(super) fn lines(ui: &mut egui::Ui, cx: &Ctx, mem: &mut ViewState, msgs: &mut Vec<Msg>) {
    let state = cx.state;
    let on_map: Vec<DeviceId> = mem
        .ptz
        .iter()
        .filter(|id| {
            let key = crate::sitemap::key_of(state, id);
            cx.site.cameras.iter().any(|(v, _)| v.camera == key)
        })
        .cloned()
        .collect();
    if on_map.is_empty() {
        last_result(ui, state);
        return;
    }
    let mut ask = false;
    for id in &on_map {
        let name = state.display_name(id);
        if let Some(run) = state
            .pan_measure
            .running
            .as_ref()
            .filter(|r| &r.device == id)
        {
            let line = ui.label(text::progress(&name, run.phase));
            polite(ui, &line);
            if button(ui, ButtonKind::Secondary, i18n::t(Key::Cancel)).clicked() {
                msgs.push(Msg::PanMeasure(MeasureMsg::Cancel));
            }
            ui.ctx().request_repaint_after(MEASURE_REPAINT);
            continue;
        }
        let key = crate::sitemap::key_of(state, id);
        match cx.site.ranges.get(&key) {
            Some(range) => note(ui, &text::range(&name, range)),
            None => note(ui, &text::unknown(&name)),
        }
        if state.pan_measure.asking.as_ref() == Some(id) {
            question(ui, mem, id, &name, msgs);
        } else if may_ask(state)
            && button(ui, ButtonKind::Secondary, text::measure_button()).clicked()
        {
            msgs.push(Msg::PanMeasure(MeasureMsg::Ask(id.clone())));
            ask = true;
        }
    }
    if ask {
        mem.measure_focus = true;
    }
    last_result(ui, state);
    ui.add_space(space::SM);
}

/// The last result. A refusal or a failure stands out in the danger colour, so a measurement
/// that gave nothing is never taken for a button that did nothing; a range reads as a note.
fn last_result(ui: &mut egui::Ui, state: &AppState) {
    let Some(last) = &state.pan_measure.last else {
        return;
    };
    let words = outcome(state, last);
    if matches!(last, Outcome::Measured { .. }) {
        let line = ui.label(words);
        polite(ui, &line);
        return;
    }
    let p = theme::palette();
    egui::Frame::new()
        .fill(p.danger_bg)
        .stroke(egui::Stroke::new(1.0, p.danger))
        .corner_radius(radius::MD)
        .inner_margin(space::SM)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let line = ui.label(egui::RichText::new(words).color(p.text));
            polite(ui, &line);
        });
}

/// The button shows only when nothing is measured and the map can be written.
fn may_ask(state: &AppState) -> bool {
    state.pan_measure.running.is_none() && !state.sitemap.read_only
}

/// The confirm question for camera `id`.
fn question(
    ui: &mut egui::Ui,
    mem: &mut ViewState,
    id: &DeviceId,
    name: &str,
    msgs: &mut Vec<Msg>,
) {
    let words = text::ask(name);
    match confirm(
        ui,
        &mut mem.measure_focus,
        &words,
        text::measure_yes(),
        |_| {},
    ) {
        Some(true) => msgs.push(Msg::PanMeasure(MeasureMsg::Start(id.clone()))),
        Some(false) => msgs.push(Msg::PanMeasure(MeasureMsg::Dismiss)),
        None => {}
    }
}

/// The last result in plain words.
fn outcome(state: &AppState, last: &Outcome) -> String {
    match last {
        Outcome::Refused(why) => text::refused(*why).to_owned(),
        Outcome::Measured { device, range } => text::range(&state.display_name(device), range),
        Outcome::Failed { device, failure } => text::failed(&state.display_name(device), failure),
    }
}
