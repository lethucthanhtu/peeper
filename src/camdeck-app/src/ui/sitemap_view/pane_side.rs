//! The side half of the built Map screen: one column of cards in the order of the mockup. Low
//! confidence first when the map is unsure, then how many cameras are placed, the open camera,
//! the cameras not on the map yet, what the last scan found, the areas with no camera, the blind
//! spots and the live stories.

mod facts;

use camdeck_geo::ConfidenceLabel;
use eframe::egui;

use super::{ViewState, badge, edit, markers, measure, sweep, tray};
use crate::i18n::{self, Key};
use crate::state::Msg;
use crate::story::site::Site;
use crate::ui::map::view::cards::{card, low, summary};
use crate::ui::story_card;
use crate::ui::theme::space;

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
            ui.set_width(ui.available_width());
            if cx.site.scale.label() == ConfidenceLabel::Low {
                low::show(ui);
            }
            summary::show(ui, counts(cx), |ui| {
                if cx.state.sitemap.read_only {
                    ui.label(i18n::t(Key::SmReadOnly));
                }
                sweep::reach_lines(ui, cx);
                measure::lines(ui, cx, mem, msgs);
            });
            facts::card(ui, cx, mem, msgs);
            tray::show(ui, cx, mem);
            card(ui, |ui| super::result::show(ui, cx.state, msgs));
            if !cx.unplaced.is_empty() {
                card(ui, |ui| {
                    crate::ui::map::side::show(ui, cx.state, cx.unplaced, None, msgs);
                });
            }
            card(ui, |ui| edit::blind_spots(ui, cx, mem, msgs));
            live_stories(ui, stories);
        });
}

/// How many cameras the map is sure, fairly sure and unsure of. A camera in the tray counts as
/// unsure: it is not on the map.
fn counts(cx: &markers::Ctx<'_>) -> summary::Counts {
    let mut counts = summary::Counts::default();
    for (view, pose) in &cx.site.cameras {
        match badge::position(cx.site, &view.camera, pose).map(|b| b.level) {
            Ok(ConfidenceLabel::Good) => counts.good += 1,
            Ok(ConfidenceLabel::Fair) => counts.fair += 1,
            _ => counts.low += 1,
        }
    }
    counts
}

/// The stories that are live now, one card each, as the story window shows them.
fn live_stories(ui: &mut egui::Ui, stories: &Site) {
    if stories.stories.is_empty() {
        return;
    }
    super::panels::heading(ui, i18n::t(Key::SmStoriesTitle));
    for story in &stories.stories {
        card(ui, |ui| story_card::card(ui, stories, story));
        ui.add_space(space::XS);
    }
}
