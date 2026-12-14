//! No map yet and nothing running. There is no build button: the build starts by itself as soon
//! as a camera is live (ADR-0078 §3), so the cards only say how the map is made.

use eframe::egui;

use super::{card, centred, layout, note, title};
use crate::i18n::map::map2d;
use crate::i18n::{self, Key};
use crate::state::AppState;

/// Draws the empty canvas and the "How the map is built" card.
pub(in crate::ui::map::view) fn show(ui: &mut egui::Ui, state: &AppState) {
    let has_cameras = !state.canonical_cameras().is_empty();
    layout(
        ui,
        |ui| {
            centred(ui, |ui| {
                title(ui, map2d::empty_title());
                note(ui, i18n::t(Key::SmEmptyBody));
            });
        },
        |ui| {
            card(ui, |ui| {
                title(ui, map2d::how_title());
                note(ui, map2d::how_auto());
                if has_cameras {
                    note(ui, i18n::t(Key::SmEmptyHint));
                } else {
                    note(ui, i18n::t(Key::SmNoCameras));
                }
            });
        },
    );
}
