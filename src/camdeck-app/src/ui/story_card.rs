//! UI: the tracking story window (ADR-0064), behind the `story-preview` feature.
//!
//! A small non-modal window, opened from its rail button and never on its own, lists the live
//! stories as cards ("Person left Gate", where they stand, the likely places as words) and a
//! schematic graph of which cameras have learned links. Nothing here raises a notification:
//! an overdue story only changes colour on its card. Like the stories, everything shown is in
//! RAM only.

mod graph;
#[cfg(test)]
mod tests;
mod text;

use std::time::{Duration, Instant};

use eframe::egui::{self, RichText};

use camdeck_sitemap::Story;

use super::detect_overlay::DetectUi;
use super::theme::{self, radius, space};
use crate::i18n::{self, Key};
use crate::state::AppState;
use crate::story::site::{self, Site};

/// Width the window opens at.
const WIDTH: f32 = 340.0;

fn open_id() -> egui::Id {
    egui::Id::unique("camdeck.story.open")
}

/// Draw the rail button with `button(ui, open)` and flip the window when it is clicked.
pub fn rail_toggle(ui: &mut egui::Ui, button: impl FnOnce(&mut egui::Ui, bool) -> egui::Response) {
    let open = ui
        .ctx()
        .data(|d| d.get_temp::<bool>(open_id()))
        .unwrap_or(false);
    if button(ui, open).clicked() {
        ui.ctx().data_mut(|d| d.insert_temp(open_id(), !open));
    }
}

/// The window, while it is open: ages the stories, then shows them. Redraws once a second so the
/// expected and overdue lines follow the clock.
pub fn window(ctx: &egui::Context, state: &AppState, detect: &mut DetectUi) {
    let mut open = ctx.data(|d| d.get_temp::<bool>(open_id())).unwrap_or(false);
    if !open {
        return;
    }
    let hub = detect.story();
    hub.tick(Instant::now());
    let site = hub.site(|key| site::camera_name(state, key));
    egui::Window::new(i18n::t(Key::StoryTitle))
        .id(egui::Id::unique("camdeck.story.window"))
        .open(&mut open)
        .collapsible(false)
        .default_width(WIDTH)
        .show(ctx, |ui| show(ui, &site));
    ctx.data_mut(|d| d.insert_temp(open_id(), open));
    ctx.request_repaint_after(Duration::from_secs(1));
}

/// The window's content: the cards (or the empty line), the camera graph and the RAM note.
pub fn show(ui: &mut egui::Ui, site: &Site) {
    let p = theme::palette();
    egui::ScrollArea::vertical().show(ui, |ui| {
        if site.stories.is_empty() {
            ui.label(RichText::new(i18n::t(Key::StoryEmpty)).color(p.text_muted));
        }
        for story in &site.stories {
            card(ui, site, story);
            ui.add_space(space::XS);
        }
        ui.separator();
        graph::show(ui, site);
        ui.add_space(space::SM);
        ui.label(
            RichText::new(i18n::t(Key::StoryRamNote))
                .size(theme::text::CAPTION)
                .color(p.text_faint),
        );
    });
}

/// One story as a framed card, read out as a single labelled group.
fn card(ui: &mut egui::Ui, site: &Site, story: &Story) {
    let p = theme::palette();
    let words = text::card(story, site);
    egui::Frame::new()
        .fill(p.bg_card)
        .stroke(egui::Stroke::new(1.0, p.border))
        .corner_radius(radius::MD)
        .inner_margin(space::SM)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.scope_builder(
                egui::UiBuilder::new()
                    .accessibility_role(egui::Role::Group)
                    .accessibility_label(words.a11y()),
                |ui| {
                    ui.label(
                        RichText::new(&words.title).font(theme::font_semibold(theme::text::BODY)),
                    );
                    if !words.state.is_empty() {
                        let color = if words.overdue { p.warning } else { p.text };
                        ui.label(RichText::new(&words.state).color(color));
                    }
                    for place in &words.places {
                        ui.label(
                            RichText::new(place)
                                .size(theme::text::BODY_SM)
                                .color(p.text_muted),
                        );
                    }
                },
            );
        });
}
