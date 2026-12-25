//! Tests for the mount guess (synthetic data only).

use std::collections::BTreeMap;

use camdeck_geo::grid::PackedGrid;
use camdeck_geo::{Estimate, Method, Source};
use serde_json::{Map, Value};

use super::*;
use crate::key::{CameraKey, View, ViewKey};
use crate::model::{
    HeightRange, Origin, PoseBasis, Provenance, Side, SiteFile, Structure, StructureKind,
};
use crate::pose::CameraPose;

mod apply;
mod facts_only;
mod placeholder;

/// The house of every test: 10 m by 8 m, its corner at the origin.
pub(super) const HOUSE: [[f32; 2]; 4] = [[0.0, 0.0], [10.0, 0.0], [10.0, 8.0], [0.0, 8.0]];

pub(super) fn building(points: &[[f32; 2]], confidence: f32) -> Structure {
    Structure {
        id: 1,
        kind: StructureKind::Building,
        points: points.to_vec(),
        height: HeightRange::default(),
        source: Provenance::Detected,
        confidence,
        uncertainty_m: 0.3,
        replaces: None,
        seen_by: Vec::new(),
        extra: Map::new(),
    }
}

pub(super) fn house(confidence: f32) -> Spatial {
    Spatial {
        structures: vec![building(&HOUSE, confidence)],
        ..Spatial::default()
    }
}

pub(super) fn at(x: f32, y: f32, sigma: f32) -> Estimate<[f32; 2]> {
    Estimate {
        value: [x, y],
        cov: [[sigma * sigma, 0.0], [0.0, sigma * sigma]],
        source: Source::Auto(Method::SharedFeatures),
    }
}

fn est(value: f32) -> Estimate<f32> {
    Estimate {
        value,
        cov: 0.25,
        source: Source::Default,
    }
}

fn pose(x: f32, y: f32) -> CameraPose {
    CameraPose {
        xy: at(x, y, 1.0),
        height_m: est(2.5),
        yaw_deg: est(90.0),
        tilt_deg: est(30.0),
        hfov_deg: est(100.0),
        distortion: [0.0, 0.0],
        reach_set_m: None,
    }
}

pub(super) fn cam(name: &str) -> CameraKey {
    CameraKey(name.to_string())
}

fn view(name: &str, view: View) -> ViewKey {
    ViewKey {
        camera: cam(name),
        view,
    }
}

/// A site with the house and the given cameras at their home view.
pub(super) fn site(cameras: &[(&str, f32, f32)]) -> SiteFile {
    let cameras = cameras
        .iter()
        .map(|&(name, x, y)| (view(name, View::Home), pose(x, y)))
        .collect();
    let grid = PackedGrid {
        origin: [-1, -2],
        w: 2,
        h: 2,
        kinds: vec![0, 1, 1, 2],
        cams: vec![0, 1, 3, 2],
    };
    let mut site = SiteFile::new(
        Origin { camera: cam("a") },
        cameras,
        grid,
        Vec::new(),
        est(1.0),
        1_800_000_000,
    );
    site.spatial = Some(house(0.9));
    site
}

fn sky(share: f32) -> Cues {
    Cues { sky: Some(share) }
}

fn stored(mount: Mount, confidence: f32) -> MountEstimate {
    MountEstimate {
        height_m: est(2.5),
        tilt_deg: est(30.0),
        mount,
        confidence,
        basis: PoseBasis {
            xy: [0.0, 0.0],
            yaw_deg: 90.0,
        },
        extra: Map::new(),
    }
}

/// Keeps `estimate` for `camera` as made at the camera's home pose now.
fn keep(site: &mut SiteFile, camera: &str, mut estimate: MountEstimate) {
    let Some(pose) = site.cameras.iter().find(|(v, _)| v.camera == cam(camera)) else {
        panic!("no camera {camera}");
    };
    estimate.basis = PoseBasis::of(pose.1);
    let spatial = site.spatial.as_mut().expect("spatial");
    spatial.mounts.insert(cam(camera), estimate);
}

fn owner(placement: Sketch) -> Option<SketchCue> {
    Some(SketchCue {
        placement,
        by_owner: true,
    })
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-4
}

#[test]
fn deep_inside_a_sure_building_is_indoor() {
    let g = guess(&house(0.9), &at(5.0, 4.0, 1.0), Cues::default());
    assert_eq!(g.mount, Mount::Indoor);
    // Lean -INSIDE_MAX * 0.9, confidence tanh(lean / 2).
    let lean = lean::INSIDE_MAX * 0.9;
    assert!(close(g.confidence, (lean / 2.0).tanh()), "{g:?}");
}

#[test]
fn well_outside_every_building_is_outdoor() {
    let g = guess(&house(0.9), &at(20.0, 4.0, 1.0), Cues::default());
    assert_eq!(g.mount, Mount::Outdoor);
    let lean = lean::OUTSIDE_MAX * 0.9;
    assert!(close(g.confidence, (lean / 2.0).tanh()), "{g:?}");
}

#[test]
fn next_to_the_outline_says_nothing() {
    for (x, y) in [(10.2, 4.0), (9.8, 4.0)] {
        let g = guess(&house(0.9), &at(x, y, 1.0), Cues::default());
        assert_eq!(g.mount, Mount::Unknown, "({x}, {y})");
        assert_eq!(g.confidence, 0.0);
    }
}

#[test]
fn an_uncertain_position_or_footprint_lowers_the_confidence() {
    let sure = guess(&house(0.9), &at(12.0, 4.0, 0.5), Cues::default());
    let vague = guess(&house(0.9), &at(12.0, 4.0, 3.0), Cues::default());
    let shaky = guess(&house(0.4), &at(12.0, 4.0, 0.5), Cues::default());
    assert_eq!(sure.mount, Mount::Outdoor);
    assert!(vague.confidence < sure.confidence, "{vague:?} vs {sure:?}");
    assert!(shaky.confidence < sure.confidence, "{shaky:?} vs {sure:?}");
}

#[test]
fn no_building_or_an_open_wall_says_nothing() {
    let none = guess(&Spatial::default(), &at(5.0, 4.0, 1.0), Cues::default());
    assert_eq!(none.mount, Mount::Unknown);
    let mut fence = building(&[[0.0, 0.0], [10.0, 0.0]], 0.9);
    fence.kind = StructureKind::Wall;
    let wall = Spatial {
        structures: vec![fence],
        ..Spatial::default()
    };
    assert_eq!(
        guess(&wall, &at(5.0, 4.0, 1.0), Cues::default()).mount,
        Mount::Unknown
    );
}

#[test]
fn inside_any_building_wins_over_outside_the_others() {
    let mut spatial = house(0.9);
    let mut shed = building(&[[30.0, 0.0], [34.0, 0.0], [34.0, 4.0], [30.0, 4.0]], 0.9);
    shed.id = 2;
    spatial.structures.push(shed);
    assert_eq!(
        guess(&spatial, &at(32.0, 2.0, 0.25), Cues::default()).mount,
        Mount::Indoor
    );
    assert_eq!(
        guess(&spatial, &at(20.0, 2.0, 0.25), Cues::default()).mount,
        Mount::Outdoor
    );
}

#[test]
fn open_sky_leans_outdoors_and_a_sliver_does_not() {
    let empty = Spatial::default();
    let full = guess(&empty, &at(0.0, 0.0, 1.0), sky(0.5));
    assert_eq!(full.mount, Mount::Outdoor);
    assert!(
        close(full.confidence, (lean::SKY_MAX / 2.0).tanh()),
        "{full:?}"
    );
    assert_eq!(
        guess(&empty, &at(0.0, 0.0, 1.0), sky(0.03)).mount,
        Mount::Unknown
    );
    assert_eq!(
        guess(&empty, &at(0.0, 0.0, 1.0), Cues { sky: None }).mount,
        Mount::Unknown
    );
    let some = guess(&empty, &at(0.0, 0.0, 1.0), sky(0.15));
    assert!(some.confidence < full.confidence);
}

#[test]
fn agreeing_signals_raise_the_confidence() {
    let place = guess(&house(0.9), &at(20.0, 4.0, 1.0), Cues::default());
    let both = guess(&house(0.9), &at(20.0, 4.0, 1.0), sky(0.5));
    assert_eq!(both.mount, Mount::Outdoor);
    assert!(both.confidence > place.confidence);
}

#[test]
fn disagreeing_signals_lower_the_confidence_below_either() {
    let inside = guess(&house(0.9), &at(5.0, 4.0, 1.0), Cues::default());
    let sky_only = guess(&Spatial::default(), &at(5.0, 4.0, 1.0), sky(0.5));
    let both = guess(&house(0.9), &at(5.0, 4.0, 1.0), sky(0.5));
    assert!(
        both.confidence < inside.confidence.min(sky_only.confidence),
        "{both:?}"
    );
    assert!(both.confidence < 0.5, "a clash must ask: {both:?}");
}

#[test]
fn sky_weakens_a_strong_inside_position_but_never_turns_it_outdoors() {
    let inside = guess(&house(0.55), &at(5.0, 4.0, 1.0), Cues::default());
    assert!(inside.confidence >= 0.5, "a strong inside call: {inside:?}");
    let both = guess(&house(0.55), &at(5.0, 4.0, 1.0), sky(0.5));
    assert_eq!(both.mount, Mount::Indoor, "a window can show sky: {both:?}");
    assert!(both.confidence < inside.confidence, "{both:?}");
}

#[test]
fn the_sketch_alone_guesses_when_nothing_is_stored() {
    assert_eq!(with_sketch(None, None), None);
    let out = with_sketch(None, owner(Sketch::Outside)).expect("a guess");
    assert_eq!(out.mount, Mount::Outdoor);
    assert!(close(out.confidence, 1.0f32.tanh()));
    let inside = with_sketch(None, owner(Sketch::Inside)).expect("a guess");
    assert_eq!(inside.mount, Mount::Indoor);
    assert!(inside.confidence < 0.5, "an area may be a yard: {inside:?}");
}

#[test]
fn an_auto_placed_or_on_the_frame_sketch_says_nothing() {
    let auto = SketchCue {
        placement: Sketch::Inside,
        by_owner: false,
    };
    for cue in [Some(auto), owner(Sketch::OnWall)] {
        let g = with_sketch(None, cue).expect("a guess");
        assert_eq!(g.mount, Mount::Unknown);
        assert_eq!(g.confidence, 0.0);
    }
}

#[test]
fn a_stored_guess_reads_back_unchanged_without_a_sketch() {
    for (mount, c) in [
        (Mount::Outdoor, 0.7),
        (Mount::Indoor, 0.3),
        (Mount::Outdoor, 1.0),
    ] {
        let g = with_sketch(Some(&stored(mount.clone(), c)), None).expect("a guess");
        assert_eq!(g.mount, mount);
        assert!((g.confidence - c.min(0.999)).abs() < 1e-3, "{g:?} from {c}");
    }
}

#[test]
fn the_sketch_adds_to_the_stored_guess() {
    let place = stored(Mount::Outdoor, 0.4);
    let agree = with_sketch(Some(&place), owner(Sketch::Outside)).expect("a guess");
    assert_eq!(agree.mount, Mount::Outdoor);
    assert!(agree.confidence > 0.5, "{agree:?}");
    let clash =
        with_sketch(Some(&stored(Mount::Outdoor, 0.7)), owner(Sketch::Inside)).expect("a guess");
    assert!(clash.confidence < 0.7, "{clash:?}");
}

#[test]
fn a_stored_mount_on_a_wall_is_kept() {
    let wall = Mount::OnWall {
        structure: 1,
        side: Side::Left,
    };
    let g = with_sketch(Some(&stored(wall.clone(), 0.8)), owner(Sketch::Inside)).expect("a guess");
    assert_eq!(
        g,
        Guess {
            mount: wall,
            confidence: 0.8
        }
    );
}

pub(super) fn cues(list: &[(&str, Cues)]) -> BTreeMap<CameraKey, Cues> {
    list.iter().map(|(n, c)| (cam(n), *c)).collect()
}

pub(super) fn mounts(site: &SiteFile) -> &BTreeMap<CameraKey, MountEstimate> {
    &site.spatial.as_ref().expect("spatial").mounts
}

#[test]
fn fill_stores_each_measured_cameras_guess() {
    let mut site = site(&[("a", 20.0, 4.0), ("b", 5.0, 4.0)]);
    fill(&mut site, &cues(&[("a", sky(0.5)), ("b", Cues::default())]));
    let a = &mounts(&site)[&cam("a")];
    assert_eq!(a.mount, Mount::Outdoor);
    assert!(a.confidence > 0.9, "{a:?}");
    assert_eq!(a.basis.xy, [20.0, 4.0]);
    assert_eq!(a.height_m.value, 2.5);
    assert_eq!(mounts(&site)[&cam("b")].mount, Mount::Indoor);
}

#[test]
fn fill_without_a_spatial_section_does_nothing() {
    let mut site = site(&[("a", 20.0, 4.0)]);
    site.spatial = None;
    fill(&mut site, &cues(&[("a", sky(0.5))]));
    assert_eq!(site.spatial, None);
}

#[test]
fn fill_keeps_unmeasured_cameras_and_existing_height() {
    let mut site = site(&[("a", 20.0, 4.0), ("b", 5.0, 4.0)]);
    let mut old = stored(Mount::Indoor, 0.9);
    old.height_m = est(4.0);
    let spatial = site.spatial.as_mut().expect("spatial");
    spatial.mounts.insert(cam("a"), old.clone());
    spatial.mounts.insert(cam("b"), old.clone());
    fill(&mut site, &cues(&[("a", sky(0.5))]));
    let a = &mounts(&site)[&cam("a")];
    assert_eq!(a.mount, Mount::Outdoor);
    assert_eq!(
        a.height_m.value, 4.0,
        "an existing estimate keeps its height"
    );
    assert_eq!(mounts(&site)[&cam("b")], old, "no cues: carried as it was");
}

#[test]
fn fill_drops_a_guess_that_says_nothing() {
    let mut site = site(&[("a", 10.1, 4.0)]);
    keep(&mut site, "a", stored(Mount::Outdoor, 0.9));
    fill(&mut site, &cues(&[("a", Cues::default())]));
    assert!(mounts(&site).is_empty());
}

#[test]
fn fill_uses_the_home_view_of_a_camera() {
    let mut site = site(&[("a", 20.0, 4.0)]);
    site.cameras
        .insert(view("a", View::Preset(1)), pose(5.0, 4.0));
    fill(&mut site, &cues(&[("a", Cues::default())]));
    assert_eq!(mounts(&site)[&cam("a")].mount, Mount::Outdoor);
}

#[test]
fn the_owner_fact_wins_over_the_filled_guess() {
    let mut site = site(&[("a", 20.0, 4.0)]);
    let spatial = site.spatial.as_mut().expect("spatial");
    spatial.set_mount_fact(cam("a"), Mount::Indoor);
    fill(&mut site, &cues(&[("a", sky(0.5))]));
    let spatial = site.spatial.as_ref().expect("spatial");
    assert_eq!(spatial.mounts[&cam("a")].mount, Mount::Outdoor);
    assert_eq!(spatial.mount_facts[&cam("a")], Mount::Indoor);
    assert_eq!(spatial.mount_of(&cam("a")), Mount::Indoor);
}

#[test]
fn filled_mounts_round_trip_through_the_site_file() {
    let mut site = site(&[("a", 20.0, 4.0), ("b", 5.0, 4.0)]);
    fill(&mut site, &cues(&[("a", sky(0.5)), ("b", Cues::default())]));
    let bytes = site.to_bytes().expect("encodes");
    let back = SiteFile::from_bytes(&bytes).expect("opens").file;
    assert_eq!(back.spatial, site.spatial);
}

#[test]
fn an_old_file_without_mounts_still_opens() {
    let site = site(&[("a", 20.0, 4.0)]);
    let bytes = site.to_bytes().expect("encodes");
    let json: Value = serde_json::from_slice(&bytes).expect("json");
    assert!(
        json["spatial"].get("mounts").is_none(),
        "nothing filled, nothing written"
    );
    let back = SiteFile::from_bytes(&bytes).expect("opens").file;
    assert!(mounts(&back).is_empty());
}

#[test]
fn an_old_estimate_without_a_mount_opens_as_unknown() {
    let mut site = site(&[("a", 20.0, 4.0)]);
    fill(&mut site, &cues(&[("a", sky(0.5))]));
    let mut json: Value = serde_json::from_slice(&site.to_bytes().expect("encodes")).expect("json");
    let entry = json["spatial"]["mounts"]["a"]
        .as_object_mut()
        .expect("an estimate");
    entry.remove("mount");
    let bytes = serde_json::to_vec(&json).expect("encodes");
    let back = SiteFile::from_bytes(&bytes).expect("opens").file;
    assert_eq!(mounts(&back)[&cam("a")].mount, Mount::Unknown);
}
