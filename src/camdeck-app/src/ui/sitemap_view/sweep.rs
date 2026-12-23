//! A running PTZ sweep on the Map screen (ADR-0064 P1): which camera is being scanned, with
//! Stop, why a sweep fell back to pictures only, and the pan ranges it found. The sweep starts
//! by itself for the cameras that are due while the screen is open (ADR-0078 section 4).

use eframe::egui::{self, RichText};

use camdeck_sitemap::model::PanReach;

use super::ViewState;
use super::markers::Ctx;
use super::panels::{button, note};
use super::words;
use crate::i18n::map::map2d;
use crate::i18n::scan as text;
use crate::sitemap::SitemapMsg;
use crate::state::{AppState, Msg};
use crate::ui::theme::{self, ButtonKind, space};

/// What the Map screen says while a sweep runs, with a map and before there is one.
pub(crate) struct Status {
    /// The title of the progress.
    pub(crate) title: &'static str,
    /// Which camera of how many, with its name once it turns.
    pub(crate) line: String,
    /// The warning that the vendor's app may send alerts, for a camera reached through a cloud.
    pub(crate) alerts: Option<&'static str>,
}

/// The progress of the running sweep; `None` when none runs.
pub(crate) fn status(state: &AppState, mem: &ViewState) -> Option<Status> {
    let sweep = &state.sitemap.sweep;
    let (k, n) = sweep.position()?;
    let line = match sweep.current() {
        Some(id) => text::sweep_progress_of(&state.display_name(id), k, n),
        None => text::sweep_progress(k, n),
    };
    Some(Status {
        title: text::sweep_title(),
        line,
        alerts: mem.swept_by_cloud.then(text::sweep_alerts),
    })
}

/// The sweep is running: which camera of how many, and Stop.
pub(super) fn progress(ui: &mut egui::Ui, state: &AppState, mem: &ViewState, msgs: &mut Vec<Msg>) {
    let Some(now) = status(state, mem) else {
        return;
    };
    ui.vertical_centered(|ui| {
        ui.add_space(space::LG * 2.0);
        ui.label(RichText::new(now.title).font(theme::font_semibold(theme::text::TITLE)));
        ui.add_space(space::SM);
        note(ui, &now.line);
        if let Some(alerts) = now.alerts {
            note(ui, alerts);
        }
        ui.add_space(space::MD);
        if button(ui, ButtonKind::Secondary, map2d::scan_stop()).clicked() {
            msgs.push(Msg::Sitemap(SitemapMsg::CancelBuild));
        }
    });
}

/// Why the last sweep fell back to pictures only, when it did.
pub(super) fn fallback_note(ui: &mut egui::Ui, state: &AppState) {
    if let Some(why) = state.sitemap.sweep.note() {
        note(ui, &text::sweep_fallback(why));
    }
}

/// One line per swept camera: how far it can pan, rounded, with a confidence word.
pub(super) fn reach_lines(ui: &mut egui::Ui, cx: &Ctx) {
    for (camera, reach) in &cx.site.reach {
        note(ui, &reach_line(&cx.name(camera), reach));
    }
}

/// "Gate can pan about 180° (fair)."
fn reach_line(name: &str, reach: &PanReach) -> String {
    let span = (reach.span_deg() / 10.0).round().clamp(0.0, 36.0) as u32 * 10;
    text::sweep_reach(name, span, words::word(reach.label()))
}
