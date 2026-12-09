//! Tests for guessed headings and forgetting an owner heading (synthetic data only).

use std::collections::BTreeMap;

use camdeck_geo::grid::PackedGrid;
use camdeck_geo::{Estimate, Method, Source};

use crate::key::{CameraKey, View, ViewKey};
use crate::model::{Origin, OwnerEdit, SiteFile};
use crate::pose::CameraPose;

fn cam(name: &str) -> CameraKey {
    CameraKey(name.to_string())
}

fn view(name: &str, v: View) -> ViewKey {
    ViewKey {
        camera: cam(name),
        view: v,
    }
}

fn home(name: &str) -> ViewKey {
    view(name, View::Home)
}

fn est(value: f32, cov: f32, source: Source) -> Estimate<f32> {
    Estimate { value, cov, source }
}

fn pose(yaw: Estimate<f32>) -> CameraPose {
    CameraPose {
        xy: Estimate {
            value: [0.0, 0.0],
            cov: [[1.0, 0.0], [0.0, 1.0]],
            source: Source::Default,
        },
        height_m: est(3.0, 0.25, Source::Default),
        yaw_deg: yaw,
        tilt_deg: est(30.0, 0.25, Source::Default),
        hfov_deg: est(100.0, 0.25, Source::Default),
        distortion: [0.0, 0.0],
    }
}

fn site_of(cameras: Vec<(ViewKey, Estimate<f32>)>) -> SiteFile {
    let cameras: BTreeMap<ViewKey, CameraPose> =
        cameras.into_iter().map(|(v, yaw)| (v, pose(yaw))).collect();
    SiteFile::new(
        Origin { camera: cam("a") },
        cameras,
        PackedGrid {
            origin: [0, 0],
            w: 0,
            h: 0,
            kinds: vec![],
            cams: vec![],
        },
        vec![],
        est(1.0, 0.25, Source::Default),
        1_800_000_000,
    )
}

fn names(site: &SiteFile) -> Vec<String> {
    site.guessed_headings()
        .into_iter()
        .map(|(c, _)| c.0)
        .collect()
}

#[test]
fn hand_off_and_unlinked_headings_are_guesses() {
    let site = site_of(vec![
        // The origin camera defines the frame: its default heading is not a guess.
        (home("a"), est(0.0, 0.0, Source::Default)),
        (
            home("b"),
            est(40.0, 4.0, Source::Auto(Method::SharedFeatures)),
        ),
        (home("c"), est(90.0, 100.0, Source::Auto(Method::Transit))),
        (home("d"), est(0.0, 2025.0, Source::Default)),
        (home("e"), est(10.0, 0.0, Source::OwnerSet)),
    ]);
    assert_eq!(names(&site), vec!["c", "d"]);
}

#[test]
fn a_camera_with_several_views_is_flagged_once_by_its_first_view() {
    let site = site_of(vec![
        (home("b"), est(90.0, 100.0, Source::Auto(Method::Transit))),
        (
            view("b", View::Preset(2)),
            est(180.0, 100.0, Source::Auto(Method::Transit)),
        ),
    ]);
    let guessed = site.guessed_headings();
    assert_eq!(guessed.len(), 1);
    assert_eq!(guessed[0].1.value, 90.0);
}

#[test]
fn question_inputs_carry_the_guessed_headings() {
    let site = site_of(vec![
        (home("a"), est(0.0, 0.0, Source::Default)),
        (home("c"), est(90.0, 100.0, Source::Auto(Method::Transit))),
    ]);
    let inputs = site.question_inputs();
    assert_eq!(inputs.headings, site.guessed_headings());
}

#[test]
fn forgetting_a_heading_drops_it_from_every_view_of_that_camera_only() {
    let fresh = || {
        site_of(vec![
            (home("b"), est(90.0, 100.0, Source::Auto(Method::Transit))),
            (
                view("b", View::Preset(2)),
                est(180.0, 100.0, Source::Auto(Method::Transit)),
            ),
            (home("c"), est(90.0, 100.0, Source::Auto(Method::Transit))),
        ])
    };
    let mut site = fresh();
    site.set_edit(home("b"), OwnerEdit::CameraYaw(30.0));
    site.set_edit(home("b"), OwnerEdit::CameraHeight(4.0));
    site.set_edit(view("b", View::Preset(2)), OwnerEdit::CameraYaw(60.0));
    site.set_edit(home("c"), OwnerEdit::CameraYaw(10.0));

    site.forget_heading(&cam("b"));

    assert_eq!(site.edits[&home("b")], vec![OwnerEdit::CameraHeight(4.0)]);
    assert!(!site.edits.contains_key(&view("b", View::Preset(2))));
    assert_eq!(site.edits[&home("c")], vec![OwnerEdit::CameraYaw(10.0)]);
    // A later build no longer applies the forgotten heading.
    let rebuilt = site.rebuilt(fresh());
    assert_ne!(rebuilt.cameras[&home("b")].yaw_deg.source, Source::OwnerSet);
}
