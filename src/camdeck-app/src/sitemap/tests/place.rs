//! "Take more photos" and "Place by hand" on the card of a camera that is not on the map: what the
//! owner placed survives a build and a restart, and taking the photos moves no camera.

use camdeck_geo::Source;

use super::auto_scan::{T0, ptz, record, records};
use super::auto_scan_start::{answer, open, saved, send, show};
use super::sweep::{grabs, scans};
use super::*;
use crate::sitemap::all_offline;

/// A wall time at which a scan that failed at [`T0`] is due again.
const NEXT_DAY: u64 = T0 + 24 * 3600;

/// Whether an effect can turn a camera: a scan, a PTZ command or a trip home.
fn moves(fx: &[Effect]) -> bool {
    let turns = |e: &Effect| match e {
        Effect::Ptz(..) => true,
        Effect::Sitemap(e) => moves_a_camera(e),
        _ => false,
    };
    scans(fx) || fx.iter().any(turns)
}

/// The photo build of `n` cameras from its start until the new map is in, at the wall time `at`.
fn photo_build(st: &mut AppState, n: u8, at: u64) -> Vec<Effect> {
    let mut all = send(st, SitemapMsg::StartBuild, at);
    assert_eq!(grabs(&all), usize::from(n), "the build runs: {all:?}");
    for i in 0..n {
        let (cam, frames) = (key(i), Frames::Day);
        all.extend(send(st, SitemapMsg::Grabbed { cam, frames }, at));
    }
    for i in 0..n {
        let (cam, analysis) = (key(i), Some(analysis(i)));
        all.extend(send(st, SitemapMsg::Analysed { cam, analysis }, at));
    }
    let asked: Vec<SitemapEffect> = all
        .iter()
        .filter_map(|e| match e {
            Effect::Sitemap(e @ SitemapEffect::Solve { .. }) => Some(e.clone()),
            _ => None,
        })
        .collect();
    let site = site_from(&asked);
    all.extend(send(st, SitemapMsg::Solved(Box::new(site)), at));
    assert_eq!(*st.sitemap.build.state(), BuildState::Ready);
    all
}

/// A map of two cameras with camera 1 placed by hand at `at`.
fn placed(at: [f32; 2]) -> AppState {
    let mut st = state_with(2);
    let site = solved_site(&mut st, 2);
    run(&mut st, SitemapMsg::Solved(Box::new(site)));
    let view = known_view(&st, 1);
    let edit = SitemapMsg::Edit(view, OwnerEdit::CameraPosition(at));
    let fx = run(&mut st, edit);
    assert!(matches!(fx[..], [SitemapEffect::Save(_)]), "{fx:?}");
    st
}

/// Where camera 1 stands and who said so.
fn stands(st: &AppState) -> ([f32; 2], Source) {
    let view = known_view(st, 1);
    let site = st.sitemap.site.as_ref().expect("a map");
    let xy = &site.cameras[&view].xy;
    (xy.value, xy.source)
}

#[test]
fn a_camera_placed_by_hand_stays_there_after_a_new_build() {
    let mut st = placed([3.0, -2.0]);
    assert_eq!(stands(&st), ([3.0, -2.0], Source::OwnerSet));
    photo_build(&mut st, 2, T0);
    assert_eq!(stands(&st), ([3.0, -2.0], Source::OwnerSet));
}

#[test]
fn a_camera_placed_by_hand_stays_there_after_a_restart_and_a_build() {
    let st = placed([3.0, -2.0]);
    let bytes = st.sitemap.site.as_ref().expect("a map").to_bytes();
    let opened = SiteFile::from_bytes(&bytes.expect("bytes")).expect("a file");
    let mut fresh = state_with(2);
    run(&mut fresh, SitemapMsg::Loaded(Some(Box::new(opened))));
    assert_eq!(stands(&fresh), ([3.0, -2.0], Source::OwnerSet));
    photo_build(&mut fresh, 2, T0);
    assert_eq!(stands(&fresh), ([3.0, -2.0], Source::OwnerSet));
}

/// Runs the photo build of `st` at [`NEXT_DAY`]: it moves nothing. Then the Map tells again that it
/// is open, as it does when a build has ended, and what follows is the automatic pass that `plain`,
/// the same Map without the photo build, starts too. Returns the state after it.
fn after_photos(mut st: AppState, mut plain: AppState) -> AppState {
    assert!(!st.sitemap.sweep.is_active(), "nothing is due at first");
    let run = photo_build(&mut st, 1, NEXT_DAY);
    assert!(!moves(&run), "taking the photos moves nothing: {run:?}");
    assert!(!st.sitemap.sweep.is_active());

    let after = show(&mut st, NEXT_DAY);
    let without = show(&mut plain, NEXT_DAY);
    let written = |fx: &[Effect]| saved(fx).map(|(records, _)| records);
    assert_eq!(written(&after), written(&without), "the same pass");
    assert_eq!(
        st.sitemap.sweep.is_active(),
        plain.sitemap.sweep.is_active()
    );
    if saved(&after).is_some() {
        assert!(scans(&answer(&mut st, &after, true)));
        assert!(scans(&answer(&mut plain, &without, true)));
    }
    st
}

#[test]
fn the_photo_build_moves_no_camera_that_could_be_scanned() {
    let map = || open(1, &[(0, record(ScanState::Done, T0, 1))]).0;
    let st = after_photos(map(), map());
    assert!(!st.scan.is_scanning(&dev(0)), "its scan is done");
}

#[test]
fn a_scan_that_came_due_during_the_photo_build_is_the_automatic_pass() {
    let map = || open(1, &[(0, record(ScanState::Failed, T0, 1))]).0;
    let st = after_photos(map(), map());
    assert!(st.scan.is_scanning(&dev(0)));
}

#[test]
fn a_camera_that_came_online_during_the_photo_build_is_turned_by_the_automatic_pass() {
    use camdeck_media::session::StateKind::{DeviceOffline, Live};
    let set = |st: &mut AppState, to| st.tiles.get_mut(&dev(0)).expect("a tile").state = to;
    let map = || {
        let mut st = ptz(1);
        set(&mut st, DeviceOffline);
        show(&mut st, T0);
        send(&mut st, SitemapMsg::ScansLoaded(records(&[])), T0);
        assert!(!st.sitemap.sweep.is_active(), "it is offline");
        set(&mut st, Live);
        st
    };
    let st = after_photos(map(), map());
    assert!(st.scan.is_scanning(&dev(0)));
}

#[test]
fn a_build_with_every_camera_offline_fails_and_asks_nobody() {
    use camdeck_media::session::StateKind::{DeviceOffline, Live};
    let mut st = state_with(2);
    assert!(!all_offline(&st), "nothing is known yet: worth a try");
    for (n, state) in [(0, DeviceOffline), (1, Live)] {
        let tile = camdeck_media::path::TileView {
            state,
            path: None,
            decoder: None,
            hint: None,
            stream: camdeck_core::caps::StreamId::Main,
            retry: None,
        };
        st.tiles.insert(dev(n), tile);
    }
    assert!(!all_offline(&st), "one camera is live");
    st.tiles.get_mut(&dev(1)).expect("a tile").state = DeviceOffline;
    assert!(all_offline(&st));
    let fx = run(&mut st, SitemapMsg::StartBuild);
    assert!(fx.is_empty(), "{fx:?}");
    assert!(matches!(st.sitemap.build.state(), BuildState::Failed(_)));
}
