//! A window nobody can see ends the Map visit, also while `App::ui` does not run.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui;

use crate::app::CamDeckApp;
use crate::app::Phase;
use crate::app::tests::{app, tokio_rt};
use crate::learned::{FsLearnedStore, LearnedStore};
use crate::sitemap::Visit;
use crate::state::{PlaybackState, PlaybackStatus};
use crate::story::Hub;
use crate::story::tests::{self as story_tests, add_appearance, add_story, serial};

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

#[test]
fn logic_expires_stories_and_schedules_the_next_wakeup_in_every_window_state() {
    let _turn = serial();
    for mode in ["hidden", "playback", "zero-cameras"] {
        let tokio = tokio_rt();
        let home = tempfile::tempdir().unwrap();
        let mut app = app(&tokio, home.path());
        let id = camdeck_core::ids::DeviceId::lan("recent");
        let mut state =
            story_tests::state_with(std::slice::from_ref(&id), story_tests::vehicles_only());
        state.settings.detection.story_appearance = true;
        let mut hub = Hub::default();
        assert!(hub.follow_settings(&state));
        let now = Instant::now();
        add_appearance(&mut hub, now - Duration::from_secs(10));
        let recent_story = add_story(&mut hub, &state, &id, now - Duration::from_secs(10));
        let expired_story = add_story(
            &mut hub,
            &state,
            &id,
            now - camdeck_sitemap::RETENTION - Duration::from_secs(10),
        );
        hub.tick(
            &state,
            now - camdeck_sitemap::RETENTION + Duration::from_secs(10),
        );
        assert_eq!(hub.stories().len(), 2, "fixture has both retained stories");
        let recent_story_remaining = camdeck_sitemap::RETENTION - Duration::from_secs(10);
        app.engine.state = state;
        *app.ui.grid.detect.story() = hub;
        app.phase = Phase::Running;
        assert!(app.engine.state.settings.detection.story_tracking);

        match mode {
            "playback" => {
                app.engine.state.playback = Some(PlaybackState {
                    device: id,
                    day: (2026, 12, 26),
                    day_start_unix: 0,
                    status: PlaybackStatus::Ready,
                    segments: Vec::new(),
                    playing: None,
                    request_id: 1,
                    cloud_segments: Vec::new(),
                    alarm_unix: None,
                    paused: None,
                    selection: None,
                    open_gen: 1,
                });
            }
            "zero-cameras" => app.engine.state.cameras.clear(),
            _ => {}
        }

        let delays = Arc::new(Mutex::new(Vec::new()));
        let recorded = Arc::clone(&delays);
        let ctx = egui::Context::default();
        let warmup = egui::RawInput::default();
        let _ = ctx.run_logic(&warmup, |_| {});
        ctx.set_request_repaint_callback(move |info| {
            recorded.lock().unwrap().push(info.delay);
        });
        let viewport = if mode == "hidden" {
            egui::ViewportInfo {
                minimized: Some(true),
                ..Default::default()
            }
        } else {
            egui::ViewportInfo::default()
        };

        pass(&mut app, &ctx, viewport);
        assert!(
            app.engine.state.settings.detection.story_tracking,
            "{mode}: story tracking remains enabled through logic"
        );

        let stories = app.ui.grid.detect.story().stories();
        assert!(
            stories.iter().all(|story| story.id != expired_story),
            "{mode}: expired story is removed: {stories:?}"
        );
        if mode != "zero-cameras" {
            assert!(
                stories.iter().any(|story| story.id == recent_story),
                "{mode}: recent story remains while its deadline is pending: {stories:?}"
            );
        } else {
            assert!(
                stories.is_empty(),
                "removing the only camera also drops its recent story: {stories:?}"
            );
        }
        let wake = delays.lock().unwrap();
        assert!(
            wake.iter().any(|delay| {
                *delay > Duration::from_millis(1) && *delay <= recent_story_remaining
            }),
            "{mode}: wake-up precedes the recent story's deadline \
             ({recent_story_remaining:?}), observed {wake:?}"
        );
    }
}

#[test]
fn quitting_after_tracking_is_disabled_wipes_learned_file_before_hub_drop() {
    let _turn = serial();
    let tokio = tokio_rt();
    let home = tempfile::tempdir().unwrap();
    let mut app = app(&tokio, home.path());
    let learned_file = app.state.settings.learned_file.clone();
    let store = FsLearnedStore::new(learned_file);
    store
        .save(&camdeck_sitemap::model::LearnedFile::new())
        .unwrap();

    app.state.settings.detection.story_tracking = true;
    let state = app.state.clone();
    assert!(app.ui.grid.detect.story().follow_settings(&state));
    assert!(store.path().exists());

    app.state.settings.detection.story_tracking = false;
    eframe::App::on_exit(&mut app, None);

    assert!(
        !store.path().exists(),
        "quit runs the real story sync before Hub drops"
    );
}
