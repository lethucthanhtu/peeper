//! The field of view and the reach the owner sets for a camera: what is stored, what it changes on
//! the map, and that no build takes it away.

use camdeck_geo::Source;
use camdeck_pano::protocol::build3d::Resolution;

use super::*;
use crate::build3d::gate::{Profile, Readiness};
use crate::build3d::{Build3dError, Build3dMsg, Build3dState};

/// The 3D gate says this PC can build.
pub(super) fn ready_for_3d(st: &mut AppState) {
    let profile = Profile {
        threads: 4,
        resolution: Resolution::Full,
    };
    let ready = Build3dMsg::Checked(Ok(Readiness::Ready(profile)));
    run(st, SitemapMsg::Build3d(ready));
}

/// A map of one camera, with the owner's field of view and reach on it.
fn answered() -> AppState {
    let mut st = state_with(1);
    let site = solved_site(&mut st, 1);
    run(&mut st, SitemapMsg::Solved(Box::new(site)));
    answer(&mut st);
    st
}

fn answer(st: &mut AppState) {
    let view = known_view(st, 0);
    for edit in [OwnerEdit::CameraHfov(72.0), OwnerEdit::CameraReach(14.0)] {
        run(st, SitemapMsg::Edit(view.clone(), edit));
    }
}

/// The owner's answer is what the map, the pose tracker and the drawn reach use.
fn assert_answered(st: &AppState) {
    let view = known_view(st, 0);
    let pose = &st.sitemap.site.as_ref().expect("a map").cameras[&view];
    assert_eq!(pose.hfov_deg.value, 72.0);
    assert_eq!(pose.hfov_deg.source, Source::OwnerSet);
    assert_eq!(reach_m(pose), 14.0);
    assert_eq!(st.sitemap.poses[&view].pose(), Some(pose));
}

#[test]
fn values_are_clamped_and_garbage_is_refused() {
    for (typed, stored) in [(5.0, 20.0), (72.0, 72.0), (179.0, 130.0)] {
        let edit = clean_edit(OwnerEdit::CameraHfov(typed));
        assert_eq!(edit, Some(OwnerEdit::CameraHfov(stored)));
    }
    for (typed, stored) in [(0.0, 3.0), (14.0, 14.0), (500.0, 30.0)] {
        let edit = clean_edit(OwnerEdit::CameraReach(typed));
        assert_eq!(edit, Some(OwnerEdit::CameraReach(stored)));
    }
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert_eq!(clean_edit(OwnerEdit::CameraHfov(bad)), None);
        assert_eq!(clean_edit(OwnerEdit::CameraReach(bad)), None);
    }
}

#[test]
fn a_reach_out_of_range_in_the_file_is_drawn_in_range() {
    let st = answered();
    let site = st.sitemap.site.as_ref().expect("a map");
    let mut pose = site.cameras[&known_view(&st, 0)].clone();
    for (stored, drawn) in [(1e9, 30.0), (-5.0, 3.0), (f32::INFINITY, 30.0)] {
        pose.reach_set_m = Some(stored);
        assert_eq!(reach_m(&pose), drawn);
    }
}

#[test]
fn the_answer_is_drawn_at_once() {
    let mut st = answered();
    assert_answered(&st);
    let view = known_view(&st, 0);
    let cells = |st: &AppState| {
        let grid = &st.sitemap.site.as_ref().expect("a map").grid;
        grid.cams.iter().filter(|c| **c != 0).count()
    };
    let far = cells(&st);
    run(&mut st, SitemapMsg::Edit(view, OwnerEdit::CameraReach(5.0)));
    assert!(cells(&st) < far, "a shorter reach covers less ground");
}

#[test]
fn a_2d_build_keeps_the_answer() {
    let mut st = answered();
    let site = solved_site(&mut st, 1);
    run(&mut st, SitemapMsg::Solved(Box::new(site)));
    assert_answered(&st);
}

#[test]
fn an_answer_given_during_a_3d_build_is_kept_and_the_3d_map_is_dropped() {
    let mut st = state_with(1);
    let site = solved_site(&mut st, 1);
    run(&mut st, SitemapMsg::Solved(Box::new(site.clone())));
    ready_for_3d(&mut st);
    run(&mut st, SitemapMsg::Build3d(Build3dMsg::Start));
    assert!(st.sitemap.build3d.state.is_busy(), "the 3D build runs");
    answer(&mut st);
    let built = Build3dMsg::Built {
        site: Box::new(site),
        peak_memory_bytes: None,
    };
    let fx = run(&mut st, SitemapMsg::Build3d(built));
    assert!(
        !fx.iter().any(|e| matches!(e, SitemapEffect::Build3d(_))),
        "nothing is installed: {fx:?}"
    );
    assert!(matches!(
        st.sitemap.build3d.state,
        Build3dState::Failed {
            error: Build3dError::Stale,
            ..
        }
    ));
    assert_answered(&st);
}
