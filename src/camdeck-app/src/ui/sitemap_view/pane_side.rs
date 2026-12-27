//! The side half of the built Map screen: one column of cards in the order of the mockup. Why
//! the map draws no prediction comes first, where it is in view without scrolling, then what
//! happened in a failed scan. Then low confidence when the map is unsure, how many cameras are
//! placed, why the open camera's side matters while that is asked, the facts of that camera, the
//! cameras not on the map yet, what the last scan found, the areas with no camera, the
//! predictions, the blind spots and the live stories.

mod aim;
mod facts;
mod unsure;

use camdeck_geo::ConfidenceLabel;
use camdeck_sitemap::build::BuildState;
use camdeck_sitemap::model::{Placement, SiteFile};
use eframe::egui;

use super::iso::PlaceFrom;
use super::{ViewState, badge, edit, markers, measure, place_label, sweep, tray};
use crate::i18n::map::badge::{self as badge_say, Word};
use crate::i18n::map::{map2d_cards, map2d_why};
use crate::i18n::{self, Key};
use crate::state::Msg;
use crate::story::PredictionState;
use crate::story::site::Site;
use crate::ui::map::view::cards::{card, failed, low, summary, why};
use crate::ui::sitemap_view::prediction;
use crate::ui::story_card;
use crate::ui::theme::space;

/// Draws the side pane.
pub(super) fn show(
    ui: &mut egui::Ui,
    cx: &markers::Ctx<'_>,
    mem: &mut ViewState,
    stories: &Site,
    prediction_state: &PredictionState,
    msgs: &mut Vec<Msg>,
) {
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if matches!(prediction_state, PredictionState::Off) {
                card(ui, |ui| prediction::status(ui, prediction_state));
            }
            let failed = matches!(cx.state.sitemap.build.state(), BuildState::Failed(_));
            if failed {
                failed::over_map_cards(ui, cx.state, msgs);
            }
            if cx.site.scale.label() == ConfidenceLabel::Low {
                low::show(ui, &unsure::body(cx));
            }
            summary::show(ui, counts(cx.site), |ui| {
                if cx.state.sitemap.read_only {
                    ui.label(i18n::t(Key::SmReadOnly));
                }
                sweep::reach_lines(ui, cx);
                measure::lines(ui, cx, mem, msgs);
            });
            why_card(ui, cx, mem);
            facts::card(ui, cx, mem, msgs);
            tray::show(ui, cx, mem, prediction_state);
            if !failed {
                card(ui, |ui| super::result::show(ui, cx.state, msgs));
            }
            if !cx.unplaced.is_empty() {
                card(ui, |ui| {
                    crate::ui::map::side::show(ui, cx.state, cx.unplaced, None, msgs);
                });
            }
            if prediction::has_panel_entries(prediction_state) {
                card(ui, |ui| {
                    prediction::panel_entries(ui, prediction_state, |camera| cx.name(camera))
                });
            }
            card(ui, |ui| edit::blind_spots(ui, cx, mem, msgs));
            live_stories(ui, stories);
        });
}

/// Above the facts of the open camera, so that it is in view: why inside or outside matters while
/// that is asked, and what the owner's answer changed for as long as it can be undone. Nothing at
/// any other time, nor for a camera in the tray, nor while the map cannot be changed.
fn why_card(ui: &mut egui::Ui, cx: &markers::Ctx<'_>, mem: &ViewState) {
    if !cx.editable() {
        return;
    }
    let Some((view, pose)) = facts::open_camera(cx, mem) else {
        return;
    };
    if badge::position(cx.site, &view.camera, pose).is_err() {
        return;
    }
    let place = cx.place(&view.camera);
    let indoor = place.side == Placement::Inside;
    if mem.correct.is_editing() {
        let reason = match place.from {
            Some(PlaceFrom::Mount) => map2d_why::from_mount(indoor).to_owned(),
            Some(PlaceFrom::Position) => map2d_why::from_position(indoor).to_owned(),
            Some(PlaceFrom::Owner) | None => place_label::badge(&place)
                .map_or_else(|| badge_say::t(Word::WhyUnsure).to_owned(), |b| b.why),
        };
        why::why(ui, &reason);
    } else if place_label::owner_said(&place) && mem.correct.corrected() == Some(&view.camera) {
        why::changed(ui, &cx.name(&view.camera), indoor);
    }
}

/// How many cameras the map is sure, fairly sure and unsure of. A camera in the tray counts as
/// unsure: it is not on the map.
fn counts(site: &SiteFile) -> summary::Counts {
    let mut counts = summary::Counts::default();
    for (view, pose) in &site.cameras {
        match badge::position(site, &view.camera, pose).map(|b| b.level) {
            Ok(ConfidenceLabel::Good) => counts.good += 1,
            Ok(ConfidenceLabel::Fair) => counts.fair += 1,
            _ => counts.low += 1,
        }
    }
    counts
}

/// "2/3 cameras placed" for the map `site`; `None` for a map with no camera.
pub(crate) fn placed_line(site: &SiteFile) -> Option<String> {
    if site.cameras.is_empty() {
        return None;
    }
    let c = counts(site);
    Some(map2d_cards::placed(c.good + c.fair, site.cameras.len()))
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
