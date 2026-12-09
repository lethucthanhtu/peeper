//! Tests of the owner's fixed headings and the recorded source of a solved heading.

use camdeck_geo::solve::Heading;
use camdeck_geo::{Method, Source};
use camdeck_sitemap::build::{Confirmed, Question};
use camdeck_sitemap::model::OwnerEdit;
use camdeck_sitemap::{CameraKey, View, ViewKey};

use super::super::CameraAnalysis;
use super::super::layout::build_site;
use super::*;

fn key(n: u8) -> CameraKey {
    CameraKey(format!("synthetic-cam-{n}"))
}

fn site_of(n: u8) -> SiteFile {
    let a: Vec<CameraAnalysis> = (0..n).map(|i| CameraAnalysis::unmeasured(key(i))).collect();
    build_site(&a, None, None, 1, false).expect("site")
}

fn view(n: u8, v: View) -> ViewKey {
    ViewKey {
        camera: key(n),
        view: v,
    }
}

fn heading_answer(n: u8, deg: f32) -> Confirmed {
    Confirmed {
        question: Question::CameraHeading {
            cam: key(n),
            guess_deg: 0.0,
        },
        value: deg,
    }
}

#[test]
fn a_kept_owner_heading_is_fixed_in_radians_at_its_solve_index() {
    let mut site = site_of(3);
    site.set_edit(view(2, View::Home), OwnerEdit::CameraYaw(90.0));
    let (k0, k1, k2) = (key(0), key(1), key(2));
    let fixed = fixed_headings(&[&k0, &k1, &k2], Some(&site), None);
    assert_eq!(fixed.len(), 1);
    assert_eq!(fixed[0].cam, 2);
    assert!((fixed[0].yaw - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
}

#[test]
fn the_home_view_heading_wins_over_a_preset_view() {
    let mut site = site_of(1);
    site.set_edit(view(0, View::Preset(1)), OwnerEdit::CameraYaw(-90.0));
    site.set_edit(view(0, View::Home), OwnerEdit::CameraYaw(45.0));
    let k0 = key(0);
    let fixed = fixed_headings(&[&k0], Some(&site), None);
    assert_eq!(fixed.len(), 1);
    assert!((fixed[0].yaw - 45f32.to_radians()).abs() < 1e-6);
}

#[test]
fn other_edits_and_no_previous_map_fix_nothing() {
    let mut site = site_of(2);
    site.set_edit(view(1, View::Home), OwnerEdit::CameraHeight(4.0));
    let (k0, k1) = (key(0), key(1));
    assert!(fixed_headings(&[&k0, &k1], Some(&site), None).is_empty());
    assert!(fixed_headings(&[&k0, &k1], None, None).is_empty());
}

#[test]
fn a_new_answer_comes_last_so_it_beats_the_kept_heading() {
    let mut site = site_of(2);
    site.set_edit(view(1, View::Home), OwnerEdit::CameraYaw(10.0));
    let (k0, k1) = (key(0), key(1));
    let answer = heading_answer(1, 200.0);
    let fixed = fixed_headings(&[&k0, &k1], Some(&site), Some(&answer));
    let last = fixed.last().expect("a fixed heading");
    assert_eq!(last.cam, 1);
    assert!((last.yaw - 200f32.to_radians()).abs() < 1e-5);
}

#[test]
fn an_answer_for_a_camera_not_in_the_solve_or_another_question_fixes_nothing() {
    let k0 = key(0);
    assert!(fixed_headings(&[&k0], None, Some(&heading_answer(5, 30.0))).is_empty());
    let height = Confirmed {
        question: Question::CameraHeight {
            cam: key(0),
            guess_m: 3.0,
        },
        value: 3.0,
    };
    assert!(fixed_headings(&[&k0], None, Some(&height)).is_empty());
}

#[test]
fn a_solved_heading_keeps_what_it_rests_on() {
    assert_eq!(yaw_source(Heading::Reference), Source::Default);
    assert_eq!(
        yaw_source(Heading::Overlap),
        Source::Auto(Method::SharedFeatures)
    );
    assert_eq!(yaw_source(Heading::Owner), Source::OwnerSet);
    assert_eq!(yaw_source(Heading::HandOff), Source::Auto(Method::Transit));
}

#[test]
fn an_answered_heading_is_kept_on_every_view_and_through_a_rebuild() {
    let a = [
        CameraAnalysis::unmeasured(key(0)),
        CameraAnalysis::unmeasured(key(1)),
    ];
    let first = build_site(&a, None, None, 1, false).expect("site");
    let answered =
        build_site(&a, Some(&heading_answer(1, 270.0)), Some(&first), 2, false).expect("site");
    let pose = &answered.cameras[&view(1, View::Home)];
    assert_eq!(pose.yaw_deg.source, Source::OwnerSet);
    assert!((pose.yaw_deg.value - -90.0).abs() < 1e-4);
    let rebuilt = build_site(&a, None, Some(&answered), 3, false).expect("site");
    assert_eq!(
        rebuilt.cameras[&view(1, View::Home)].yaw_deg.value,
        pose.yaw_deg.value
    );
    assert!(
        rebuilt
            .guessed_headings()
            .iter()
            .all(|(cam, _)| *cam != key(1))
    );
}

#[test]
fn a_camera_that_moved_loses_its_owner_heading_and_settling_ones_keep_it() {
    use std::time::Instant;

    use camdeck_sitemap::pose::PoseState;

    let mut site = site_of(3);
    for n in 0..3 {
        site.set_edit(view(n, View::Home), OwnerEdit::CameraYaw(30.0));
    }
    site.set_edit(view(1, View::Home), OwnerEdit::CameraHeight(4.0));
    let mut s = SitemapState {
        site: Some(site),
        ..SitemapState::default()
    };
    let since = Instant::now();
    s.poses
        .insert(view(1, View::Home), PoseState::Unknown { since });
    s.poses.insert(
        view(2, View::Home),
        PoseState::Settling {
            since,
            expect: None,
        },
    );
    forget_moved_headings(&mut s);
    let site = s.site.expect("site");
    let (k0, k1, k2) = (key(0), key(1), key(2));
    let kept: Vec<usize> = fixed_headings(&[&k0, &k1, &k2], Some(&site), None)
        .iter()
        .map(|f| f.cam)
        .collect();
    assert_eq!(kept, vec![0, 2]);
    assert_eq!(
        site.edits[&view(1, View::Home)],
        vec![OwnerEdit::CameraHeight(4.0)],
        "other edits stay"
    );
}
