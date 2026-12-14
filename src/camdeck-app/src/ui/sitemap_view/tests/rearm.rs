//! The automatic build starts again when a new camera comes live, never after a Cancel with the
//! same cameras, and never when a camera only drops out and comes back (ADR-0078 S1). Called on
//! its own, the screen before a map still never starts one over a map, a read-only file or a
//! running sweep.

use eframe::egui;

use super::super::{ViewState, prebuild};
use super::sweep::{a_plan, state as ptz_state};
use super::{dev, effects, frame, live, starts, state_with, state_with_map};
use crate::i18n;
use crate::sitemap::SitemapMsg;
use crate::state::scan::{ScanEvent, make_scannable};
use crate::state::{AppState, Msg};
use crate::ui::theme;

/// Sends what one frame of the view asked for; returns how many builds it started.
fn step(state: &mut AppState, mem: &mut ViewState) -> usize {
    let sent = frame(state, mem);
    let n = starts(&sent);
    for m in sent {
        crate::state::update(state, m);
    }
    n
}

#[test]
fn a_new_live_camera_after_a_cancel_starts_one_build() {
    let mut state = state_with(2);
    let mut mem = ViewState::default();
    live(&mut state, 0);
    assert_eq!(step(&mut state, &mut mem), 1);
    effects(&mut state, SitemapMsg::CancelBuild);
    assert_eq!(step(&mut state, &mut mem), 0, "same cameras after Cancel");
    live(&mut state, 1);
    assert_eq!(step(&mut state, &mut mem), 1, "a new camera is live");
    effects(&mut state, SitemapMsg::CancelBuild);
    assert_eq!(step(&mut state, &mut mem), 0);
}

#[test]
fn a_camera_that_drops_out_and_returns_does_not_start_a_build() {
    let mut state = state_with(2);
    let mut mem = ViewState::default();
    live(&mut state, 0);
    live(&mut state, 1);
    assert_eq!(step(&mut state, &mut mem), 1);
    effects(&mut state, SitemapMsg::CancelBuild);
    state.tiles.remove(&dev(1));
    assert_eq!(step(&mut state, &mut mem), 0, "a camera dropped out");
    live(&mut state, 1);
    assert_eq!(step(&mut state, &mut mem), 0, "the same camera is back");
}

/// How many builds one frame of [`prebuild`] alone starts for `state`, with camera 0 live.
fn prebuild_starts(mut state: AppState) -> usize {
    live(&mut state, 0);
    let ctx = egui::Context::default();
    i18n::install_fonts(&ctx);
    theme::install(&ctx);
    let mut sent = Vec::new();
    let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
        sent = prebuild(ui, &state, &mut ViewState::default());
    });
    out.textures_delta.clear();
    starts(&sent)
}

#[test]
fn the_screen_before_a_map_never_starts_over_a_map_a_read_only_file_or_a_sweep() {
    assert_eq!(prebuild_starts(state_with(2)), 1, "the plain case starts");
    // A map read from site.json at startup: the build is still idle.
    let mut loaded = state_with(2);
    loaded.sitemap.site = state_with_map(2).sitemap.site;
    assert_eq!(prebuild_starts(loaded), 0, "a map is there");
    let mut read_only = state_with(2);
    read_only.sitemap.read_only = true;
    assert_eq!(prebuild_starts(read_only), 0, "the file is read-only");
    let mut sweeping = ptz_state();
    make_scannable(&mut sweeping, &dev(0));
    crate::state::update(&mut sweeping, Msg::Scan(ScanEvent::Approve));
    crate::state::update(
        &mut sweeping,
        Msg::Sitemap(SitemapMsg::SweepThenBuild(vec![(dev(0), a_plan())])),
    );
    assert!(sweeping.sitemap.sweep.is_active());
    assert_eq!(prebuild_starts(sweeping), 0, "a sweep runs");
}
