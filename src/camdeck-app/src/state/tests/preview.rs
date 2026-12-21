//! Release builds (preview off) keep the 2D map closed and its build pipeline idle.

use super::*;
use camdeck_pano::protocol::build3d::Resolution;
use camdeck_sitemap::model::Opened;

use crate::build3d::{Build3dMsg, Build3dState, Profile, Readiness};
use crate::sitemap::{SitemapEffect, SitemapMsg};

fn release_state() -> AppState {
    let mut st = plain_state();
    st.preview = false;
    st
}

#[test]
fn the_preview_flag_follows_the_cargo_feature() {
    assert_eq!(plain_state().preview, cfg!(feature = "preview"));
}

#[test]
fn without_preview_no_msg_opens_the_map() {
    let mut st = release_state();
    for msg in [Msg::OpenMap, Msg::ToggleMap, Msg::ToggleMap] {
        assert!(update(&mut st, msg).is_empty());
        assert!(!st.map_open);
    }
}

#[test]
fn without_preview_no_msg_starts_the_map_build() {
    let mut st = release_state();
    for msg in [
        SitemapMsg::StartBuild,
        SitemapMsg::SweepThenBuild(Vec::new()),
        SitemapMsg::RetryInDaylight,
        SitemapMsg::DaylightDue(1),
    ] {
        assert!(update(&mut st, Msg::Sitemap(msg)).is_empty());
    }
    assert!(!st.sitemap.retry.waiting);
    assert!(!st.sitemap.build.is_busy());
}

#[test]
fn with_preview_the_map_opens_and_a_daylight_retry_is_armed() {
    let mut st = plain_state();
    st.preview = true;
    update(&mut st, Msg::OpenMap);
    assert!(st.map_open);
    update(&mut st, Msg::Sitemap(SitemapMsg::RetryInDaylight));
    assert!(st.sitemap.retry.waiting);
}

/// A release build that finds a map file from an earlier developer build.
fn loaded_map() -> Msg {
    Msg::Sitemap(SitemapMsg::Loaded(Some(Box::new(Opened {
        file: crate::build3d::runner::fake::site(1.0),
        read_only: false,
    }))))
}

fn probes_the_pc(fx: &[Effect]) -> bool {
    fx.iter()
        .any(|e| matches!(e, Effect::Sitemap(SitemapEffect::Build3d(_))))
}

#[test]
fn without_preview_a_saved_map_does_not_start_the_3d_check() {
    let mut st = release_state();
    assert!(!probes_the_pc(&update(&mut st, loaded_map())));
    let pan = SitemapMsg::Panned(camdeck_core::ids::DeviceId::lan("synthetic-1"), 0.5);
    assert!(!probes_the_pc(&update(&mut st, Msg::Sitemap(pan))));
    assert_eq!(st.sitemap.build3d.state, Build3dState::Unchecked);
}

#[test]
fn without_preview_no_msg_starts_the_3d_build() {
    // A saved map and a PC that passed the check: only the gate stands between Start and a build.
    let profile = Profile {
        threads: 4,
        resolution: Resolution::Full,
    };
    let mut st = release_state();
    update(&mut st, loaded_map());
    let checked = Build3dMsg::Checked(Ok(Readiness::Ready(profile)));
    update(&mut st, Msg::Sitemap(SitemapMsg::Build3d(checked)));
    assert_eq!(st.sitemap.build3d.state, Build3dState::Ready(profile));
    for msg in [Build3dMsg::Check, Build3dMsg::Start] {
        assert!(update(&mut st, Msg::Sitemap(SitemapMsg::Build3d(msg))).is_empty());
    }
    assert_eq!(st.sitemap.build3d.state, Build3dState::Ready(profile));
}

#[test]
fn with_preview_a_saved_map_starts_the_3d_check() {
    let mut st = plain_state();
    st.preview = true;
    assert!(probes_the_pc(&update(&mut st, loaded_map())));
}
