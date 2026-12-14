//! A sweep or a build is running: how far it got and Stop. The canvas stays empty until the
//! map is done; no guess of the result is drawn.

use std::time::Duration;

use eframe::egui::{self, accesskit::Live};

use camdeck_sitemap::build::BuildState;

use super::{button, card, centred, layout, note, title};
use crate::i18n::map::map2d;
use crate::i18n::scan as sweep;
use crate::i18n::{self, Key};
use crate::sitemap::SitemapMsg;
use crate::state::{AppState, Msg};
use crate::ui::theme::{ButtonKind, space};

/// How often the progress is drawn again while a scan runs.
const REPAINT: Duration = Duration::from_millis(500);

/// What the progress card says: its title, the line under it, and the bar when the count is
/// known.
struct Progress {
    title: &'static str,
    line: String,
    bar: Option<(usize, usize)>,
}

fn progress(state: &AppState) -> Progress {
    let sm = &state.sitemap;
    if sm.sweep.is_active() {
        let line = sm
            .sweep
            .position()
            .map(|(k, n)| sweep::sweep_progress(k, n))
            .unwrap_or_default();
        return Progress {
            title: sweep::sweep_title(),
            line,
            bar: None,
        };
    }
    let (line, bar) = match sm.build.state() {
        BuildState::Analysing { done, of } => (map2d::scan_count(*done, *of), Some((*done, *of))),
        BuildState::Draft => (i18n::t(Key::SmPlacing).to_owned(), None),
        _ => (i18n::t(Key::SmCapturing).to_owned(), None),
    };
    Progress {
        title: map2d::scan_title(),
        line,
        bar,
    }
}

/// Draws the scanning canvas and the progress card with Stop.
pub(in crate::ui::map::view) fn show(ui: &mut egui::Ui, state: &AppState, msgs: &mut Vec<Msg>) {
    ui.ctx().request_repaint_after(REPAINT);
    let now = progress(state);
    layout(
        ui,
        |ui| centred(ui, |ui| drop(note(ui, map2d::scan_canvas()))),
        |ui| {
            card(ui, |ui| {
                title(ui, now.title);
                if let Some((done, of)) = now.bar {
                    bar(ui, done, of);
                }
                let line = note(ui, &now.line);
                ui.ctx()
                    .accesskit_node_builder(line.id, |node| node.set_live(Live::Polite));
                ui.add_space(space::XS);
                if button(ui, ButtonKind::Secondary, map2d::scan_stop(), true).clicked() {
                    msgs.push(Msg::Sitemap(SitemapMsg::CancelBuild));
                }
            });
        },
    );
}

/// The progress bar, named with its count for a screen reader.
fn bar(ui: &mut egui::Ui, done: usize, of: usize) {
    let share = if of == 0 {
        0.0
    } else {
        done as f32 / of as f32
    };
    let resp = ui.add(egui::ProgressBar::new(share).show_percentage());
    let name = map2d::scan_bar_a11y(done, of);
    ui.ctx().accesskit_node_builder(resp.id, |node| {
        node.set_role(egui::accesskit::Role::ProgressIndicator);
        node.set_label(name);
    });
}
