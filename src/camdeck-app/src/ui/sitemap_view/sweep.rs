//! A running PTZ sweep on the Map screen (ADR-0064 P1): which camera is being scanned, with
//! Cancel, why a sweep fell back to pictures only, and the pan ranges it found. The build never
//! starts a sweep by itself (ADR-0078 §3); the S4 scan card brings the option back.

use eframe::egui::{self, RichText};

use camdeck_sitemap::model::PanReach;

use super::markers::Ctx;
use super::panels::{button, note};
use super::words;
use crate::i18n::scan as text;
use crate::i18n::{self, Key};
use crate::sitemap::SitemapMsg;
use crate::state::{AppState, Msg};
use crate::ui::theme::{self, ButtonKind, space};

/// The sweep is running: which camera of how many, and Cancel.
pub(super) fn progress(ui: &mut egui::Ui, state: &AppState, msgs: &mut Vec<Msg>) {
    let line = state
        .sitemap
        .sweep
        .position()
        .map(|(k, n)| text::sweep_progress(k, n))
        .unwrap_or_default();
    ui.vertical_centered(|ui| {
        ui.add_space(space::LG * 2.0);
        ui.label(RichText::new(text::sweep_title()).font(theme::font_semibold(theme::text::TITLE)));
        ui.add_space(space::SM);
        note(ui, &line);
        ui.add_space(space::MD);
        if button(ui, ButtonKind::Secondary, i18n::t(Key::Cancel)).clicked() {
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
