//! Owner: T23. UI: settings.
//!
//! Signature stub from T21: `ui/mod.rs` already calls `show`, so T23 fills in the body
//! without touching `ui/mod.rs`.

use eframe::egui;

use crate::state::{AppState, Msg};

/// Body of the Settings dialog window. Empty until T23.
pub fn show(_ui: &mut egui::Ui, _state: &AppState) -> Vec<Msg> {
    Vec::new()
}
