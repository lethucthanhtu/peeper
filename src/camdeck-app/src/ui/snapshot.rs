//! Owner: T22. UI: snapshot.
//!
//! Signature stub from T21: `ui/mod.rs` already calls `show`, so T22 fills in the body
//! without touching `ui/mod.rs`.

use eframe::egui;

use camdeck_core::ids::DeviceId;

use crate::state::{AppState, Msg};

/// Snapshot button of one tile, drawn over the tile rect. Empty until T22.
pub fn show(_ui: &mut egui::Ui, _state: &AppState, _id: &DeviceId) -> Vec<Msg> {
    Vec::new()
}
