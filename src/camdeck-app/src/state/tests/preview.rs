//! Release builds (preview off) keep the 2D map closed and its build pipeline idle.

use super::*;
use crate::sitemap::SitemapMsg;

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
