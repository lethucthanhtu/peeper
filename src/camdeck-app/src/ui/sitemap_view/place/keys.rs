//! The keys of placing by hand.

use camdeck_sitemap::ViewKey;
use camdeck_sitemap::model::OwnerEdit;
use eframe::egui::{self, Event, InputState, Key};

use super::super::markers;
use crate::sitemap::SitemapMsg;
use crate::state::Msg;

/// With Shift, an arrow key makes this many steps.
const BIG_STEP: f32 = 4.0;

/// How many steps one arrow key makes: one, or [`BIG_STEP`] with Shift.
pub(super) fn pace(ui: &egui::Ui) -> f32 {
    if ui.input(|i| i.modifiers.shift) {
        BIG_STEP
    } else {
        1.0
    }
}

/// Whether Enter or Space was pressed, the keys that click a button.
pub(super) fn entered(i: &InputState) -> bool {
    i.key_pressed(Key::Enter) || i.key_pressed(Key::Space)
}

/// Whether Enter or Space is being held down. egui clicks again on each repeat, so the press that
/// started placing would also put the camera down.
pub(super) fn held(i: &InputState) -> bool {
    let repeats = |e: &Event| {
        matches!(
            e,
            Event::Key {
                key: Key::Enter | Key::Space,
                pressed: true,
                repeat: true,
                ..
            }
        )
    };
    i.events.iter().any(repeats)
}

/// Where an arrow key moves the outline: one cell, or more with Shift.
pub(super) fn stepped(
    ui: &egui::Ui,
    resp: &egui::Response,
    view: &ViewKey,
    at: [f32; 2],
) -> Option<[f32; 2]> {
    let Some(Msg::Sitemap(SitemapMsg::Edit(_, OwnerEdit::CameraPosition(to)))) =
        markers::arrow_keys(ui, resp, view, at)
    else {
        return None;
    };
    let by = pace(ui);
    Some([at[0] + (to[0] - at[0]) * by, at[1] + (to[1] - at[1]) * by])
}
