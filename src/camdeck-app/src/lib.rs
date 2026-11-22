//! CamDeck desktop app: composition root and egui UI.
#![deny(unsafe_code)]

pub mod app;
#[allow(unsafe_code)]
pub mod gl_upload;
pub mod i18n;
pub mod logging;
pub mod paths;
pub mod perf;
#[allow(unsafe_code)]
pub mod single_instance;
pub mod state;
pub mod ui;
pub mod wiring;
