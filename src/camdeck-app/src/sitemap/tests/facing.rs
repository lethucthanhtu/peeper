//! The facing marks: pans the PTZ observer already reads turn the shown heading, moves make it
//! unknown, and a rebuild takes fresh anchors. No camera is involved.

use camdeck_sitemap::facing::{Facing, FacingSource};

use super::*;
use crate::state::PtzObservation;
use crate::state::scan::{ScanEffect, ScanStep};

/// One camera on a freshly built map.
fn built() -> AppState {
    let mut st = state_with(1);
    let site = solved_site(&mut st, 1);
    run(&mut st, SitemapMsg::Solved(Box::new(site)));
    run(&mut st, SitemapMsg::Answer(Answer::Skip));
    st
}

fn stored_yaw(st: &AppState) -> f32 {
    let site = st.sitemap.site.as_ref().expect("a map");
    site.cameras[&known_view(st, 0)].yaw_deg.value
}

fn facing_of(st: &AppState) -> Facing {
    facings(&st.sitemap)[&known_view(st, 0)]
}

fn pan(st: &mut AppState, pan: f32) {
    run(st, SitemapMsg::Panned(dev(0), pan));
}

fn manual_move(st: &mut AppState) {
    let v = PtzVelocity {
        pan: 0.5,
        tilt: 0.0,
        zoom: 0.0,
    };
    observe_at(st, &ptz(0, PtzCmd::Move(v)), Instant::now());
}

fn turned(f: Facing, from: f32) -> f32 {
    let yaw = f.heading().map_or(f32::NAN, |h| h.yaw_deg);
    camdeck_sitemap::build::wrap_deg(yaw - from + 180.0) - 180.0
}

#[test]
fn a_built_camera_faces_its_stored_heading() {
    let st = built();
    let h = facing_of(&st).heading().expect("known");
    assert_eq!(h.source, FacingSource::Stored);
    assert!((h.yaw_deg - stored_yaw(&st)).abs() < 0.01);
}

#[test]
fn a_reported_pan_turns_the_mark_without_a_rebuild() {
    let mut st = built();
    let yaw = stored_yaw(&st);
    pan(&mut st, 0.0); // the anchor: the stored heading applies
    pan(&mut st, 0.25); // turned outside Peeper by 45 degrees
    let f = facing_of(&st);
    assert_eq!(f.heading().map(|h| h.source), Some(FacingSource::Reported));
    assert!((turned(f, yaw) - 45.0).abs() < 0.01, "{f:?}");
}

#[test]
fn a_manual_move_makes_the_direction_unknown_until_the_camera_reports_again() {
    let mut st = built();
    let yaw = stored_yaw(&st);
    pan(&mut st, 0.1);
    manual_move(&mut st);
    assert_eq!(facing_of(&st), Facing::Unknown);
    pan(&mut st, -0.4); // the observer's next stable read after the move
    assert!((turned(facing_of(&st), yaw) + 90.0).abs() < 0.01);
}

#[test]
fn a_moved_camera_without_a_pan_anchor_stays_unknown() {
    let mut st = built();
    manual_move(&mut st);
    pan(&mut st, 0.3); // read while the stored heading no longer applies
    assert_eq!(facing_of(&st), Facing::Unknown);
}

#[test]
fn scan_moves_are_moves_too() {
    let mut st = built();
    let pulse = ScanStep::Pulse {
        velocity: PtzVelocity {
            pan: 0.3,
            tilt: 0.0,
            zoom: 0.0,
        },
        millis: 400,
    };
    let step = |step| {
        Effect::Scan(ScanEffect::Move {
            seq: 1,
            device: dev(0),
            step,
        })
    };
    observe_at(&mut st, &step(pulse), Instant::now());
    assert_eq!(facing_of(&st), Facing::Unknown);
    assert!(settling(&st, 0));

    let mut st = built();
    let park = Effect::Scan(ScanEffect::Park {
        seq: 1,
        device: dev(0),
        home: PresetId::new("1"),
        fire_and_forget: false,
    });
    observe_at(&mut st, &park, Instant::now());
    let expect = st.sitemap.poses.values().find_map(|p| match p {
        PoseState::Settling { expect, .. } => Some(*expect),
        _ => None,
    });
    assert_eq!(expect, Some(Some(View::Preset(1))));
}

#[test]
fn a_rebuild_takes_new_anchors() {
    let mut st = built();
    pan(&mut st, 0.0);
    pan(&mut st, 0.5);
    let site = solved_site(&mut st, 1);
    run(&mut st, SitemapMsg::Solved(Box::new(site)));
    assert!(st.sitemap.pans.is_empty());
    assert_eq!(
        facing_of(&st).heading().map(|h| h.source),
        Some(FacingSource::Stored)
    );
}

#[test]
fn a_camera_not_on_the_map_keeps_no_pans() {
    let mut st = state_with(1);
    pan(&mut st, 0.2);
    assert!(st.sitemap.pans.is_empty());
    assert!(facings(&st.sitemap).is_empty());
}

#[test]
fn one_observer_read_sends_the_preset_and_the_pan() {
    let sent = std::cell::RefCell::new(Vec::new());
    observed(
        &|m| sent.borrow_mut().push(m),
        &dev(0),
        PtzObservation::Unknown,
        0.2,
    );
    let sent = sent.into_inner();
    assert!(matches!(
        sent[0],
        Msg::PtzObserved(_, PtzObservation::Unknown)
    ));
    assert!(matches!(sent[1], Msg::Sitemap(SitemapMsg::Panned(_, p)) if p == 0.2));
}

#[test]
fn a_removed_camera_added_again_does_not_face_its_old_way() {
    let mut st = built();
    pan(&mut st, 0.0);
    pan(&mut st, 0.25); // turned 45 degrees before it was removed
    crate::state::update(&mut st, Msg::RemoveCamera(dev(0)));
    assert!(st.sitemap.pans.is_empty());
    let cam = CameraConfig::new(
        dev(0),
        "Camera 0",
        ProviderId::lan(),
        PresetKey::new("generic"),
        "192.0.2.10",
    );
    let done = camdeck_config::import_done::ImportDone {
        version: 1,
        imported_at: String::new(),
        source_root: Default::default(),
        serials: Vec::new(),
        skipped: false,
    };
    crate::state::update(&mut st, Msg::ImportCameras(vec![cam], done));
    pan(&mut st, 0.6); // the re-added camera's first read takes a fresh anchor
    let h = facing_of(&st).heading().expect("known");
    assert_eq!(h.source, FacingSource::Stored);
    assert!((h.yaw_deg - stored_yaw(&st)).abs() < 0.01);
}

#[test]
fn a_pan_within_the_reading_noise_changes_nothing() {
    let mut st = built();
    pan(&mut st, 0.0);
    pan(&mut st, 0.25);
    let (track, shown) = (st.sitemap.pans.clone(), facing_of(&st));
    pan(&mut st, 0.253); // the observer's next idle read, a hair off
    assert_eq!(st.sitemap.pans, track);
    assert_eq!(facing_of(&st), shown);
}
