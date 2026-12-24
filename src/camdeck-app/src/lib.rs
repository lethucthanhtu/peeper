//! Peeper (internal name CamDeck) desktop app: composition root and egui UI.
#![deny(unsafe_code)]

// First, so `ui_global!` is in scope for the modules below.
#[macro_use]
mod global;
pub mod actions;
pub mod app;
pub mod area_sync;
pub mod autostart;
pub mod brand;
pub mod build3d;
pub mod cam_settings;
pub mod camera_label;
pub mod clip;
pub mod cloud;
pub mod composition;
pub mod day_events;
pub mod decode_status;
pub mod detect;
pub mod detection_area;
pub mod eco;
pub mod engine;
pub mod gamepad;
#[allow(unsafe_code)]
pub mod gl_sharp;
#[allow(unsafe_code)]
pub mod gl_upload;
pub mod i18n;
pub mod learned;
pub mod links;
pub mod logging;
pub mod maintenance;
pub mod mcp;
pub mod mcp_clipboard;
pub mod mcp_confirm;
pub mod mcp_http;
#[allow(unsafe_code)]
pub mod names;
pub mod notify_toast;
pub mod pan_measure;
pub mod paths;
pub mod perf;
pub mod picture_cache;
pub mod popup_a11y;
pub mod popup_os;
#[allow(unsafe_code)]
pub mod popup_owner;
pub mod ports;
pub mod preset_arrival;
pub mod preset_schedule;
pub mod preset_thumbs;
pub mod preset_undo;
pub mod ptz_failure;
pub mod ptz_observe;
pub mod quick;
pub mod record_sync;
pub mod saved_folder;
#[allow(unsafe_code)]
pub mod single_instance;
pub mod sitemap;
#[allow(unsafe_code)]
pub mod snap_layouts;
pub mod state;
pub mod storage_drive;
pub mod story;
pub mod sync_escrow;
pub mod sync_flow;
pub mod sync_keys;
pub mod sync_mode;
pub mod talk;
#[cfg(test)]
mod test_home;
pub mod tray;
pub mod ui;
pub mod update;
/// The old name of [`composition`], kept so existing callers compile.
pub mod wiring {
    pub use crate::composition::*;
}
