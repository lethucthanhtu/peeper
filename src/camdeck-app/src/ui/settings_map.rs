//! Settings, Local detection tab: the "Auto-turn to scan" switch of the 2D map (ADR-0088).
//!
//! One row bound to `map.auto_scan` (on by default). A changed copy of the map config goes out as
//! [`Msg::SetMapConfig`]; switching off also stops a scan the Map began by itself.

use eframe::egui;

use super::theme;
use crate::i18n::{self, Key};
use crate::state::{AppState, Msg};

/// Draws the switch with its hint; returns the message that saves the change, if the switch was
/// flipped this frame.
pub(crate) fn show(ui: &mut egui::Ui, state: &AppState) -> Option<Msg> {
    let mut cfg = state.settings.map.clone();
    ui.add_space(theme::space::MD);
    theme::settings_group(ui, |ui| {
        theme::toggle_row(
            ui,
            i18n::t(Key::SettingsMapAutoScan),
            Some(i18n::t(Key::SettingsMapAutoScanHint)),
            &mut cfg.auto_scan,
        );
    });
    (cfg != state.settings.map).then_some(Msg::SetMapConfig(cfg))
}

#[cfg(test)]
mod tests;
