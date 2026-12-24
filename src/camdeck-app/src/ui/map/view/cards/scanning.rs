//! A sweep or a build is running: how far it got and Stop. With no saved map the canvas stays
//! empty until the map is done; no guess of the result is drawn. A saved map stays beside [`side`].

use std::time::Duration;

use eframe::egui::{self, Align, Layout, RichText, accesskit::Live, accesskit::Role};

use camdeck_sitemap::build::BuildState;

use super::{card, centred, layout, note, title};
use crate::i18n::map::{map2d, map2d_sweep};
use crate::i18n::{self, Key};
use crate::sitemap::SitemapMsg;
use crate::state::{AppState, Msg};
use crate::ui::map::a11y::set_a11y;
use crate::ui::sitemap_view::{ViewState, sweep};
use crate::ui::theme::{self, ButtonKind, radius, size, space, text};

/// How often the progress is drawn again while a scan runs.
const REPAINT: Duration = Duration::from_millis(500);
/// The height of the progress bar.
const BAR_H: f32 = 10.0;
/// The side of the stop icon and the inner margin of the Stop button.
const ICON: f32 = 16.0;
const STOP_PAD: f32 = space::MD;
/// The 1 px border of the Stop button.
const STOP_STROKE: f32 = 1.0;

/// What the progress card says: its title, the line under it, the bar when the count is known,
/// and the warning about alerts from a vendor's app.
struct Progress {
    title: &'static str,
    line: String,
    bar: Option<(usize, usize)>,
    alerts: Option<&'static str>,
}

fn progress(state: &AppState, mem: &ViewState) -> Progress {
    if let Some(now) = sweep::status(state, mem) {
        return Progress {
            title: now.title,
            line: now.line,
            bar: None,
            alerts: now.alerts,
        };
    }
    let (line, bar) = match state.sitemap.build.state() {
        BuildState::Analysing { done, of } => (map2d::scan_count(*done, *of), Some((*done, *of))),
        BuildState::Draft => (i18n::t(Key::SmPlacing).to_owned(), None),
        _ => (i18n::t(Key::SmCapturing).to_owned(), None),
    };
    Progress {
        title: map2d::scan_title(),
        line,
        bar,
        alerts: None,
    }
}

/// Draws the empty scanning canvas and the progress card with Stop.
pub(in crate::ui::map::view) fn show(
    ui: &mut egui::Ui,
    state: &AppState,
    mem: &ViewState,
    msgs: &mut Vec<Msg>,
) {
    layout(
        ui,
        |ui| centred(ui, |ui| drop(note(ui, map2d::scan_canvas()))),
        |ui| side(ui, state, mem, msgs),
    );
}

/// The progress card with Stop, and what happens to the saved map when there is one.
pub(crate) fn side(ui: &mut egui::Ui, state: &AppState, mem: &ViewState, msgs: &mut Vec<Msg>) {
    ui.ctx().request_repaint_after(REPAINT);
    let now = progress(state, mem);
    card(ui, |ui| {
        title(ui, now.title);
        match now.bar {
            Some((done, of)) => {
                count_row(ui, &now.line, done, of);
                bar(ui, done, of);
            }
            None => {
                let line = note(ui, &now.line);
                ui.ctx()
                    .accesskit_node_builder(line.id, |node| node.set_live(Live::Polite));
            }
        }
        if let Some(alerts) = now.alerts {
            note(ui, alerts);
        }
        if state.sitemap.site.is_some() {
            note(ui, map2d_sweep::kept_while_scanning());
        }
        ui.add_space(space::XS);
        if stop(ui).clicked() {
            msgs.push(Msg::Sitemap(SitemapMsg::CancelBuild));
        }
    });
}

/// The share of the cameras done, from 0 to 1.
fn share(done: usize, of: usize) -> f32 {
    if of == 0 {
        0.0
    } else {
        done as f32 / of as f32
    }
}

/// The row above the bar: the count on the left, announced as it changes, and the percent on
/// the right.
fn count_row(ui: &mut egui::Ui, line: &str, done: usize, of: usize) {
    let pal = theme::palette();
    ui.horizontal(|ui| {
        let count = ui.label(
            RichText::new(line)
                .font(theme::font_semibold(text::BODY_SM))
                .color(pal.text),
        );
        ui.ctx()
            .accesskit_node_builder(count.id, |node| node.set_live(Live::Polite));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let percent = (share(done, of) * 100.0).round();
            ui.label(
                RichText::new(format!("{percent}%"))
                    .font(theme::font(text::BODY_SM))
                    .color(pal.text_muted),
            );
        });
    });
}

/// The 10 px progress bar: an accent fill in a dark track with a 1 px border, named with its
/// count for a screen reader.
fn bar(ui: &mut egui::Ui, done: usize, of: usize) {
    let pal = theme::palette();
    let (rect, resp) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), BAR_H),
        egui::Sense::hover(),
    );
    let round = BAR_H / 2.0;
    let painter = ui.painter();
    painter.rect_filled(rect, round, pal.bg_app);
    let mut fill = rect;
    fill.max.x = rect.left() + rect.width() * share(done, of);
    if fill.width() > 0.0 {
        painter.rect_filled(fill, round, pal.accent);
    }
    painter.rect_stroke(
        rect,
        round,
        egui::Stroke::new(1.0, pal.border_strong),
        egui::StrokeKind::Inside,
    );
    let name = map2d::scan_bar_a11y(done, of);
    resp.widget_info(|| {
        let mut info = egui::WidgetInfo::labeled(Role::ProgressIndicator, true, &name);
        info.value = Some(f64::from(share(done, of)) * 100.0);
        info
    });
}

/// The 32 px Stop button with its square stop icon before the words.
fn stop(ui: &mut egui::Ui) -> egui::Response {
    let pal = theme::palette();
    let label = map2d::scan_stop();
    let resp = ui
        .scope(|ui| {
            ui.spacing_mut().button_padding = egui::vec2(STOP_PAD, 0.0);
            let words = RichText::new(label)
                .font(theme::font_semibold(text::BODY_SM))
                .color(pal.text);
            let icon = egui::Atom::custom(
                egui::IdSalt::new(("map2d", "scan", "stop-icon")),
                egui::vec2(ICON, ICON),
            );
            let btn = egui::Button::new((icon, words))
                .fill(pal.bg_hover)
                .stroke(egui::Stroke::new(STOP_STROKE, pal.border_strong))
                .corner_radius(radius::CONTROL)
                .min_size(egui::vec2(0.0, size::MIN_HIT));
            theme::add_kind(ui, ButtonKind::Secondary, btn, true)
        })
        .inner;
    let s = ICON / 16.0;
    // The icon slot starts after the frame's padding and its stroke.
    let origin = egui::pos2(
        resp.rect.left() + STOP_PAD + STOP_STROKE,
        resp.rect.center().y - ICON / 2.0,
    );
    let square = egui::Rect::from_min_size(
        origin + egui::vec2(3.5 * s, 3.5 * s),
        egui::vec2(9.0 * s, 9.0 * s),
    );
    ui.painter().rect_stroke(
        square,
        1.5 * s,
        egui::Stroke::new(1.5 * s, pal.text),
        egui::StrokeKind::Middle,
    );
    theme::paint_focus_ring(ui, &resp, radius::CONTROL);
    set_a11y(ui, &resp, Role::Button, label, None);
    resp
}
