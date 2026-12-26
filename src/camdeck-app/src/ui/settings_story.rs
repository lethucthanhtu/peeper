//! Settings, Detection tab: the "Tracking story" switch (ADR-0064).
//!
//! One row bound to `detection.story_tracking` (on for fresh installs only). It persists the same way as the
//! rest of the Detection tab: a changed copy of the detection config goes out as
//! [`Msg::SetDetectionConfig`], and the story hub follows the saved value on its next poll.

use eframe::egui;

use super::theme;
use crate::i18n::{self, Key};
use crate::state::{AppState, Msg};

/// Draws the Tracking story switch with its one-line privacy hint; returns the message that
/// saves the change, if the switch was flipped this frame.
pub(crate) fn show(ui: &mut egui::Ui, state: &AppState) -> Option<Msg> {
    let mut cfg = state.settings.detection.clone();
    ui.add_space(theme::space::MD);
    theme::settings_group(ui, |ui| {
        theme::toggle_row(
            ui,
            i18n::t(Key::StoryTitle),
            Some(i18n::t(Key::SettingsStoryTrackingHint)),
            &mut cfg.story_tracking,
        );
    });
    (cfg != state.settings.detection).then_some(Msg::SetDetectionConfig(cfg))
}

#[cfg(test)]
mod tests;
