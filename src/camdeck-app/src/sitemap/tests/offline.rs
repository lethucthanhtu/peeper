//! Build map leaves out the cameras the app knows are offline (ADR-0069, owner decision Q-36).

use camdeck_core::caps::StreamId;
use camdeck_media::path::TileView;
use camdeck_media::session::StateKind;
use camdeck_sitemap::build::Outcome;

use super::*;
use crate::names::VendorInfo;

fn tile(state: StateKind) -> TileView {
    TileView {
        state,
        path: None,
        decoder: None,
        hint: None,
        stream: StreamId::Main,
        retry: None,
    }
}

fn grabbed(fx: &[SitemapEffect]) -> Vec<CameraKey> {
    fx.iter()
        .filter_map(|e| match e {
            SitemapEffect::GrabStills { cam, .. } => Some(cam.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn an_offline_camera_is_not_asked_for_a_still() {
    let mut st = state_with(3);
    st.tiles.insert(dev(1), tile(StateKind::DeviceOffline));
    st.tiles.insert(dev(0), tile(StateKind::Live));

    let fx = run(&mut st, SitemapMsg::StartBuild);

    // Camera 0 is live and camera 2 is unknown: both get a try. Only camera 1 is skipped.
    assert_eq!(grabbed(&fx), [key(0), key(2)]);
    assert_eq!(st.sitemap.build.outcome(&key(1)), Some(Outcome::Offline));
    assert_eq!(st.sitemap.build.outcome(&key(2)), None);
}

#[test]
fn a_camera_that_is_merely_reconnecting_is_still_asked() {
    let mut st = state_with(2);
    st.tiles.insert(dev(0), tile(StateKind::Reconnecting));
    st.tiles.insert(dev(1), tile(StateKind::Closed));

    let fx = run(&mut st, SitemapMsg::StartBuild);

    assert_eq!(grabbed(&fx), [key(0), key(1)]);
}

#[test]
fn a_new_offline_camera_is_not_solved_into_the_site() {
    let mut st = state_with(3);
    st.tiles.insert(dev(1), tile(StateKind::DeviceOffline));
    run(&mut st, SitemapMsg::StartBuild);
    for i in [0, 2] {
        run(
            &mut st,
            SitemapMsg::Grabbed {
                cam: key(i),
                frames: Frames::Day,
            },
        );
    }
    let mut last = Vec::new();
    for i in [0, 2] {
        last = run(
            &mut st,
            SitemapMsg::Analysed {
                cam: key(i),
                analysis: Some(analysis(i)),
            },
        );
    }

    let Some(SitemapEffect::Solve { cams, .. }) = last.first() else {
        panic!("expected a Solve effect, got {last:?}");
    };
    assert_eq!(cams, &[key(0), key(2)]);
    assert_eq!(st.sitemap.build.summary().offline, 1);
}

#[test]
fn an_offline_camera_that_has_a_place_stays_in_the_solve() {
    let mut st = state_with(2);
    st.sitemap.site = Some(solved_site(&mut st, 2));
    st.sitemap.build = Default::default();
    st.tiles.insert(dev(1), tile(StateKind::DeviceOffline));

    run(&mut st, SitemapMsg::StartBuild);
    run(
        &mut st,
        SitemapMsg::Grabbed {
            cam: key(0),
            frames: Frames::Day,
        },
    );
    let fx = run(
        &mut st,
        SitemapMsg::Analysed {
            cam: key(0),
            analysis: Some(analysis(0)),
        },
    );

    let Some(SitemapEffect::Solve { cams, .. }) = fx.first() else {
        panic!("expected a Solve effect, got {fx:?}");
    };
    assert_eq!(cams, &[key(0), key(1)], "its place and edits are kept");
}

/// Cameras 0 and 1 are two sources of one physical camera; camera 2 is another camera.
fn state_with_twins() -> AppState {
    let mut st = state_with(3);
    for n in [0, 1] {
        st.names.insert(
            dev(n),
            VendorInfo {
                serial: Some("SYNTHETIC-SERIAL-0001".to_owned()),
                ..VendorInfo::default()
            },
        );
    }
    assert_eq!(
        st.canonical_cameras().len(),
        2,
        "the fixture must link the twins"
    );
    st
}

#[test]
fn twins_are_offline_only_when_every_source_is_offline() {
    let mut st = state_with_twins();
    st.tiles.insert(dev(0), tile(StateKind::DeviceOffline));
    st.tiles.insert(dev(1), tile(StateKind::DeviceOffline));

    let fx = run(&mut st, SitemapMsg::StartBuild);

    assert_eq!(grabbed(&fx), [key(2)]);
    assert_eq!(st.sitemap.build.outcome(&key(0)), Some(Outcome::Offline));
}

#[test]
fn a_twin_with_one_source_online_is_still_built() {
    let mut st = state_with_twins();
    st.tiles.insert(dev(0), tile(StateKind::DeviceOffline));
    st.tiles.insert(dev(1), tile(StateKind::Live));

    let fx = run(&mut st, SitemapMsg::StartBuild);

    assert_eq!(grabbed(&fx), [key(0), key(2)]);
}

#[test]
fn a_twin_with_one_source_unknown_is_still_built() {
    let mut st = state_with_twins();
    st.tiles.insert(dev(0), tile(StateKind::DeviceOffline));

    let fx = run(&mut st, SitemapMsg::StartBuild);

    assert_eq!(grabbed(&fx), [key(0), key(2)]);
}
