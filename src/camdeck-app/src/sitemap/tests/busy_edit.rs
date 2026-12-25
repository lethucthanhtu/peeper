//! While a scan or a build of the map runs, no change by hand reaches the map: the scan would draw
//! over it, or the change would land on a map that is about to be replaced.

use camdeck_geo::grid::BlindSpot;
use camdeck_sitemap::build::BuildState;
use camdeck_sitemap::model::BlindSpotEntry;

use super::auto_scan::record;
use super::auto_scan_start::open;
use super::*;
use crate::build3d::Build3dMsg;

/// The map of two cameras, saved, with nothing running.
fn mapped() -> AppState {
    let mut st = state_with(2);
    let site = solved_site(&mut st, 2);
    run(&mut st, SitemapMsg::Solved(Box::new(site)));
    assert_eq!(*st.sitemap.build.state(), BuildState::Ready);
    st
}

/// The same map while a build takes pictures.
fn building() -> AppState {
    let mut st = mapped();
    run(&mut st, SitemapMsg::StartBuild);
    assert!(st.sitemap.build.is_busy(), "the build runs");
    st
}

/// The same map while the app's own scan turns the cameras.
fn scanning() -> AppState {
    let (mut st, _) = open(2, &[(0, record(ScanState::Failed, 1, 1))]);
    assert!(st.sitemap.sweep.is_active(), "the scan runs");
    // The 3D check a preview build asks for once per map comes along, already asked.
    let saved = mapped().sitemap;
    st.sitemap.site = saved.site;
    st.sitemap.build3d = saved.build3d;
    st
}

/// What `m` asks the app to do. The wake-up of the live headings is left out: it follows every
/// message and changes nothing on the map.
pub(super) fn changes(st: &mut AppState, m: SitemapMsg) -> Vec<SitemapEffect> {
    let mut fx = run(st, m);
    fx.retain(|e| !matches!(e, SitemapEffect::WakeLive { .. }));
    fx
}

/// The message `m` makes changes the map at rest, and does nothing while a build or a scan runs.
/// `m` may first put on the map what its message needs.
fn only_at_rest(m: impl Fn(&mut AppState) -> SitemapMsg) {
    let mut rest = mapped();
    let msg = m(&mut rest);
    let fx = run(&mut rest, msg);
    assert!(
        matches!(fx[..], [SitemapEffect::Save(_)]),
        "at rest: {fx:?}"
    );
    for (what, mut st) in [("a build", building()), ("a scan", scanning())] {
        let msg = m(&mut st);
        let before = (st.sitemap.site.clone(), st.sitemap.poses.clone());
        assert_eq!(changes(&mut st, msg), [], "during {what}");
        let after = (st.sitemap.site.clone(), st.sitemap.poses.clone());
        assert_eq!(after, before, "during {what}");
    }
}

fn edit(st: &AppState, edit: OwnerEdit) -> SitemapMsg {
    SitemapMsg::Edit(known_view(st, 0), edit)
}

#[test]
fn the_map_is_editable_only_at_rest_and_when_it_may_be_written() {
    let mut newer = mapped();
    newer.sitemap.read_only = true;
    assert!(mapped().sitemap.editable(), "at rest");
    assert!(!newer.sitemap.editable(), "read-only");
    assert!(!building().sitemap.editable(), "a build");
    assert!(!scanning().sitemap.editable(), "a scan");
}

#[test]
fn a_camera_is_not_placed_by_hand_during_a_scan() {
    only_at_rest(|st| edit(st, OwnerEdit::CameraPosition([3.0, -2.0])));
}

#[test]
fn a_heading_is_not_set_during_a_scan() {
    only_at_rest(|st| edit(st, OwnerEdit::CameraYaw(77.0)));
}

#[test]
fn a_field_of_view_is_not_set_during_a_scan() {
    only_at_rest(|st| edit(st, OwnerEdit::CameraHfov(72.0)));
}

#[test]
fn a_reach_is_not_set_during_a_scan() {
    only_at_rest(|st| edit(st, OwnerEdit::CameraReach(14.0)));
}

#[test]
fn a_3d_build_does_not_start_during_a_scan() {
    let started = |mut st: AppState| {
        super::owner_view::ready_for_3d(&mut st);
        let fx = changes(&mut st, SitemapMsg::Build3d(Build3dMsg::Start));
        (fx.len(), st.sitemap.build3d.state.is_busy())
    };
    assert_eq!(started(mapped()), (1, true), "at rest");
    assert_eq!(started(building()), (0, false));
    assert_eq!(started(scanning()), (0, false));
}

#[test]
fn a_heading_is_not_undone_during_a_scan() {
    only_at_rest(|st| {
        let view = known_view(st, 0);
        let site = st.sitemap.site.as_mut().expect("a map");
        let was = site.cameras[&view].yaw_deg;
        let set = was.value + 40.0;
        site.set_edit(view.clone(), OwnerEdit::CameraYaw(set));
        SitemapMsg::UndoHeading(HeadingUndo {
            view,
            set,
            was,
            built_at: site.built_at,
        })
    });
}

#[test]
fn a_mount_is_not_answered_during_a_scan() {
    only_at_rest(|_| SitemapMsg::SetMountFact {
        camera: key(0),
        mount: camdeck_sitemap::model::Mount::Outdoor,
    });
}

#[test]
fn a_distance_is_not_set_during_a_scan() {
    only_at_rest(|_| SitemapMsg::SetKnownDistance {
        a: key(0),
        b: key(1),
        metres: 12.0,
    });
}

#[test]
fn a_blind_spot_is_not_renamed_during_a_scan() {
    let spot = BlindSpotEntry {
        key: 9,
        name: None,
        spot: BlindSpot {
            id: 9,
            cells: vec![(10, 10), (10, 11)],
            centroid_m: [2.6, 2.8],
            area_m2: 0.125,
        },
        extra: serde_json::Map::new(),
    };
    let named = |mut st: AppState| {
        let site = st.sitemap.site.as_mut().expect("a map");
        site.blind_spots = vec![spot.clone()];
        let name = Some("Side gate".to_owned());
        let fx = changes(&mut st, SitemapMsg::RenameBlindSpot { key: 9, name });
        let site = st.sitemap.site.as_ref().expect("a map");
        (fx.len(), site.blind_spots[0].name.is_some())
    };
    assert_eq!(named(mapped()), (1, true), "at rest");
    assert_eq!(named(building()), (0, false));
    assert_eq!(named(scanning()), (0, false));
}
