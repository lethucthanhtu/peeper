//! The last build failed and there is no map. A red banner over the canvas says so in plain
//! words (the raw error stays in the log) with Retry; the cards say what happened.

use eframe::egui::{self, RichText, accesskit::Live, accesskit::Role};

use super::{button, card, layout, note, title};
use crate::i18n::map::map2d;
use crate::sitemap::SitemapMsg;
use crate::state::{AppState, Msg};
use crate::ui::sitemap_view::result;
use crate::ui::theme::{self, ButtonKind, radius, space};

/// Draws the banner over the empty canvas and the "Scan interrupted" cards.
pub(in crate::ui::map::view) fn show(ui: &mut egui::Ui, state: &AppState, msgs: &mut Vec<Msg>) {
    let writable = !state.sitemap.read_only;
    let mut retry = false;
    layout(
        ui,
        |ui| {
            retry = ui.vertical_centered(|ui| banner(ui, writable)).inner;
        },
        |ui| {
            card(ui, |ui| {
                title(ui, map2d::failed_title());
                note(ui, map2d::failed_body());
            });
            card(ui, |ui| {
                title(ui, map2d::what_happened());
                if !result::show_any(ui, state, msgs) {
                    note(ui, map2d::no_result());
                }
            });
        },
    );
    if retry {
        msgs.push(Msg::Sitemap(SitemapMsg::StartBuild));
    }
}

/// The banner alone, above a map that is still shown after a failed scan: Retry starts a new one.
pub(crate) fn over_map(ui: &mut egui::Ui, state: &AppState, msgs: &mut Vec<Msg>) {
    if banner(ui, !state.sitemap.read_only) {
        msgs.push(Msg::Sitemap(SitemapMsg::StartBuild));
    }
}

/// The red banner: the kind sentence, announced at once, and Retry. Returns whether Retry was
/// pressed.
fn banner(ui: &mut egui::Ui, writable: bool) -> bool {
    let pal = theme::palette();
    egui::Frame::new()
        .fill(pal.danger_bg)
        .stroke(egui::Stroke::new(1.0, pal.danger))
        .corner_radius(radius::MODAL)
        .inner_margin(egui::Margin::symmetric(space::S14 as i8, space::MD as i8))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = space::MD;
                let said = map2d::err_scan_stopped();
                let line = ui.label(RichText::new(said).color(pal.text));
                ui.ctx().accesskit_node_builder(line.id, |node| {
                    node.set_role(Role::Alert);
                    node.set_label(said);
                    node.set_live(Live::Assertive);
                });
                button(ui, ButtonKind::Primary, map2d::err_retry(), writable).clicked()
            })
            .inner
        })
        .inner
}
