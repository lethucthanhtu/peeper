//! Every way out of the Map screen ends its visit once, and only an open Map takes a `MapShown`.

use super::*;
use crate::sitemap::{ScanRecords, SitemapEffect, SitemapMsg, Visit};
use crate::state::scan::make_scannable;
use camdeck_core::caps::PtzCaps;

/// What the Map screen tells about camera `id`, which can turn.
fn shown(id: &DeviceId) -> Msg {
    let caps = PtzCaps {
        continuous: true,
        presets: true,
        ..PtzCaps::default()
    };
    Msg::Sitemap(SitemapMsg::MapShown(vec![(id.clone(), caps)]))
}

/// Camera a can be scanned and the scan records were read; the Map screen is closed.
fn ready() -> (AppState, DeviceId) {
    let (mut st, [a, ..]) = sketch_state();
    make_scannable(&mut st, &a);
    update(
        &mut st,
        Msg::Sitemap(SitemapMsg::ScansLoaded(ScanRecords::default())),
    );
    (st, a)
}

/// The Map screen is open and the first scan waits for its record to reach the disk.
fn waiting() -> (AppState, DeviceId) {
    let (mut st, a) = ready();
    update(&mut st, Msg::OpenMap);
    let fx = update(&mut st, shown(&a));
    assert_eq!(saves(&fx), 1, "the scan of the due camera begins: {fx:?}");
    assert!(st.sitemap.sweep.is_active());
    (st, a)
}

fn saves(fx: &[Effect]) -> usize {
    fx.iter()
        .filter(|e| matches!(e, Effect::Sitemap(SitemapEffect::SaveScans { .. })))
        .count()
}

/// Leaves by `out`: the waiting camera gets its old record back once, and a second close
/// changes nothing.
fn leaves_once(out: impl FnOnce(&DeviceId) -> Msg) {
    let (mut st, a) = waiting();
    let fx = update(&mut st, out(&a));
    assert!(!st.map_open);
    assert_eq!(st.sitemap.visit, Visit::Away);
    assert_eq!(saves(&fx), 1, "{fx:?}");
    assert!(!st.sitemap.sweep.is_active());
    let again = update(&mut st, Msg::CloseMap);
    assert!(again.is_empty(), "the visit is over already: {again:?}");
}

#[test]
fn the_close_button_ends_the_visit_once() {
    leaves_once(|_| Msg::CloseMap);
}

#[test]
fn the_map_toggle_ends_the_visit_once() {
    leaves_once(|_| Msg::ToggleMap);
}

#[test]
fn opening_a_camera_from_the_map_ends_the_visit_once() {
    leaves_once(|a| Msg::OpenCameraFromMap(a.clone()));
}

#[test]
fn opening_playback_ends_the_visit_once() {
    leaves_once(|a| Msg::OpenPlayback {
        device: a.clone(),
        day: (2026, 12, 23),
        day_start_unix: 0,
    });
}

/// Playback opened from the grid must leave a sweep alone that the owner started elsewhere.
#[test]
fn a_map_that_is_not_open_has_no_visit_to_end() {
    let (mut st, a) = waiting();
    st.map_open = false;
    for out in [
        Msg::CloseMap,
        Msg::OpenCameraFromMap(a.clone()),
        Msg::OpenPlayback {
            device: a.clone(),
            day: (2026, 12, 23),
            day_start_unix: 0,
        },
    ] {
        let fx = update(&mut st, out);
        assert_eq!(saves(&fx), 0, "{fx:?}");
        assert!(st.sitemap.sweep.is_active());
    }
}

/// The screen can close in the frame that queued a `MapShown`.
#[test]
fn a_late_map_shown_starts_nothing() {
    let (mut st, a) = ready();
    update(&mut st, Msg::OpenMap);
    update(&mut st, Msg::CloseMap);
    let fx = update(&mut st, shown(&a));
    assert!(fx.is_empty(), "{fx:?}");
    assert_eq!(st.sitemap.visit, Visit::Away);
    assert!(!st.sitemap.sweep.is_active());
}

#[test]
fn a_fresh_start_shows_no_map_and_scans_nothing() {
    let (st, _) = ready();
    assert!(!st.map_open);
    assert_eq!(st.sitemap.visit, Visit::Away);
    assert!(!st.sitemap.sweep.is_active());
}
