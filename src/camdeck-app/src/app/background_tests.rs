//! A window nobody can see ends the Map visit, also while `App::ui` does not run.

use std::sync::atomic::Ordering;

use eframe::egui;

use crate::app::CamDeckApp;
use crate::app::Phase;
use crate::app::tests::{app, tokio_rt};
use crate::sitemap::Visit;

/// Runs `App::logic` once with what the OS says about the window.
fn pass(app: &mut CamDeckApp, ctx: &egui::Context, info: egui::ViewportInfo) {
    let mut raw = egui::RawInput::default();
    raw.viewports.insert(egui::ViewportId::ROOT, info);
    let mut frame = eframe::Frame::_new_kittest();
    let _ = ctx.run_logic(&raw, |ctx| eframe::App::logic(app, ctx, &mut frame));
}

/// The visit after one pass over an open Map with the window as `info` says.
fn visit_after(info: egui::ViewportInfo) -> (Visit, bool) {
    let tokio = tokio_rt();
    let home = tempfile::tempdir().unwrap();
    let mut app = app(&tokio, home.path());
    app.phase = Phase::Running;
    app.tray_available = true;
    app.state.settings.close_to_tray = true;
    app.state.map_open = true;
    app.state.sitemap.visit = Visit::Served;
    let closes = info.close_requested();
    pass(&mut app, &egui::Context::default(), info);
    assert!(app.state.map_open, "the Map screen itself stays open");
    (
        app.state.sitemap.visit,
        closes && app.hidden_to_tray.load(Ordering::Acquire),
    )
}

#[test]
fn hiding_to_the_tray_ends_the_map_visit() {
    let info = egui::ViewportInfo {
        events: vec![egui::ViewportEvent::Close],
        minimized: Some(false),
        ..Default::default()
    };
    assert_eq!(visit_after(info), (Visit::Away, true));
}

#[test]
fn minimising_ends_the_map_visit() {
    let info = egui::ViewportInfo {
        minimized: Some(true),
        ..Default::default()
    };
    assert_eq!(visit_after(info), (Visit::Away, false));
}

#[test]
fn losing_only_the_focus_keeps_the_map_visit() {
    let info = egui::ViewportInfo {
        minimized: Some(false),
        focused: Some(false),
        ..Default::default()
    };
    assert_eq!(visit_after(info), (Visit::Served, false));
}
