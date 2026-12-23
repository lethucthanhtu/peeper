//! "Sweep PTZ cameras first": the scan queue, the hook at the end of each scan, the fallbacks
//! and where the pan ranges end up. No camera is involved; scans end by replaced controller or
//! by a fake runner answer.

use camdeck_core::caps::PtzCaps;
use camdeck_core::ids::PresetId;
use camdeck_geo::ConfidenceLabel;
use camdeck_pano::manifest::{
    Anchor, FramePose, FrameRecord, Outcome, ScanMode, StitchResult, StitchStatus,
};

use super::*;
use crate::sitemap::sweep::{Fallback, scan_finished};
use crate::state::scan::{
    AbortReason, ConfigMode, ScanBudget, ScanController, ScanEffect, ScanEvent, ScanInput,
    ScanPlan, ScanReport, StartError, plan, reduce_at,
};

/// A preset plan over four presets of a camera that has presets.
fn a_plan() -> ScanPlan {
    let caps = PtzCaps {
        continuous: true,
        presets: true,
        ..PtzCaps::default()
    };
    let cfg = crate::state::scan::ScanConfig {
        presets: (1..=4).map(|i| PresetId::new(i.to_string())).collect(),
        home: PresetId::new("1"),
        mode: ConfigMode::Presets {
            stops: vec![PresetId::new("2"), PresetId::new("3")],
        },
        hfov_prior_deg: 60.0,
    };
    plan(&caps, &cfg).expect("a plan")
}

/// An approved session with `n` cameras.
fn approved(n: u8) -> AppState {
    let mut st = state_with(n);
    st.scan.approved = true;
    for i in 0..n {
        crate::state::scan::make_scannable(&mut st, &dev(i));
    }
    st
}

fn go(st: &mut AppState, m: SitemapMsg) -> Vec<Effect> {
    update(st, m)
}

fn plans(n: u8) -> Vec<(DeviceId, ScanPlan)> {
    (0..n).map(|i| (dev(i), a_plan())).collect()
}

pub(super) fn grabs(fx: &[Effect]) -> usize {
    fx.iter()
        .filter(|e| matches!(e, Effect::Sitemap(SitemapEffect::GrabStills { .. })))
        .count()
}

pub(super) fn scans(fx: &[Effect]) -> bool {
    fx.iter().any(|e| matches!(e, Effect::Scan(_)))
}

/// A frame taken at preset `n`.
fn frame(index: u32, preset: u32) -> FrameRecord {
    FrameRecord {
        index,
        file: format!("frames/{index:02}.jpg"),
        anchor: Anchor::Preset(preset),
        captured: "2026-12-10T10:00:00Z".to_owned(),
        settle_ms: 500,
        unstable: false,
        masks: Vec::new(),
        pulse: None,
        measured_shift: None,
    }
}

fn pose(index: u32, yaw: f64) -> FramePose {
    FramePose {
        index,
        yaw,
        pitch: 0.0,
        roll: 0.0,
        confidence: 0.9,
    }
}

/// A finished scan of camera `n`: the frame at home sits at yaw 10, the range is -30..170.
pub(super) fn report(n: u8, placed: u32, lost: u32, cut: bool) -> ScanReport {
    ScanReport {
        device: dev(n),
        mode: ScanMode::Preset,
        outcome: Outcome::Done,
        abort_reason: None,
        failure: None,
        home_preset: 1,
        frames: (0..placed).map(|i| frame(i, i + 1)).collect(),
        skipped_steps: Vec::new(),
        stitch: Some(StitchResult {
            status: StitchStatus::Ok,
            focal_px: 500.0,
            hfov_deg: None,
            width: 2000,
            height: 400,
            yaw_range_deg: [-30.0, 170.0],
            pitch_range_deg: [-10.0, 10.0],
            poses: (0..placed)
                .map(|i| pose(i, 10.0 + f64::from(i) * 40.0))
                .collect(),
            unregistered: (placed..placed + lost).collect(),
        }),
        moves: 4,
        park_skipped: false,
        parked: Some(true),
        home_answered: true,
        budget_cut: cut,
    }
}

/// The scan of the first camera is over: the controller is idle again, as when the hook runs.
pub(super) fn finish(st: &mut AppState, rep: &ScanReport) -> Vec<Effect> {
    st.scan.controller = ScanController::default();
    scan_finished(st, rep, Now::at(Instant::now()))
}

pub(super) fn runner(st: &mut AppState, input: ScanInput, now: Instant) -> Vec<Effect> {
    let seq = st.scan.seq;
    reduce_at(st, ScanEvent::Runner { seq, input }, now)
}

/// Lets a stopped scan finish: the move answers, the cooldown passes, the park answers.
pub(super) fn wind_down(st: &mut AppState) -> Vec<Effect> {
    let now = Instant::now();
    runner(st, ScanInput::MoveDone, now);
    let later = now + ScanBudget::COOLDOWN + Duration::from_secs(1);
    runner(st, ScanInput::Tick, later);
    runner(st, ScanInput::ParkDone, later)
}

/// Uses up the scan moves of this hour with scans that are cut short.
pub(super) fn spend_budget(st: &mut AppState) {
    let now = Instant::now();
    let ctl = &mut st.scan.controller;
    for _ in 0..ScanBudget::MOVES_PER_WINDOW {
        let (device, plan) = (dev(0), a_plan());
        ctl.step(now, ScanInput::Start { device, plan });
        ctl.step(now, ScanInput::Abort(AbortReason::Shutdown));
    }
}

#[test]
fn the_sweep_starts_its_scan_without_the_sessions_approval() {
    let mut st = approved(1);
    st.scan.approved = false;
    let fx = go(&mut st, SitemapMsg::SweepThenBuild(plans(1)));
    assert!(scans(&fx), "{fx:?}");
    assert!(st.scan.is_scanning(&dev(0)));
    assert!(!st.scan.approved);
}

#[test]
fn when_the_first_scan_is_refused_the_build_runs_with_a_reason() {
    let mut st = approved(1);
    st.scan.approved = false;
    st.settings.eco = true;
    let fx = go(&mut st, SitemapMsg::SweepThenBuild(plans(1)));
    assert!(!scans(&fx), "{fx:?}");
    assert_eq!(grabs(&fx), 1);
    assert_eq!(
        st.sitemap.sweep.note(),
        Some(Fallback::Refused(StartError::Eco))
    );
    assert!(!st.sitemap.sweep.is_active());
    assert!(st.sitemap.build.is_busy());
}

#[test]
fn an_approved_sweep_starts_the_first_scan_and_waits_with_the_build() {
    let mut st = approved(2);
    let fx = go(&mut st, SitemapMsg::SweepThenBuild(plans(2)));
    assert!(scans(&fx), "{fx:?}");
    assert_eq!(grabs(&fx), 0, "the build waits for the sweep");
    assert!(st.scan.is_scanning(&dev(0)));
    assert_eq!(st.sitemap.sweep.current(), Some(&dev(0)));
    assert_eq!(st.sitemap.sweep.position(), Some((1, 2)));
    assert_eq!(st.sitemap.sweep.note(), None);
}

#[test]
fn no_scannable_camera_builds_from_stills_and_says_so() {
    let mut st = approved(1);
    let fx = go(&mut st, SitemapMsg::SweepThenBuild(Vec::new()));
    assert!(!scans(&fx));
    assert_eq!(grabs(&fx), 1);
    assert_eq!(st.sitemap.sweep.note(), Some(Fallback::NoCamera));
}

#[test]
fn build_map_is_ignored_while_the_sweep_runs() {
    let mut st = approved(2);
    go(&mut st, SitemapMsg::SweepThenBuild(plans(2)));
    let fx = go(&mut st, SitemapMsg::StartBuild);
    assert!(fx.is_empty(), "{fx:?}");
    let again = go(&mut st, SitemapMsg::SweepThenBuild(plans(2)));
    assert!(again.is_empty(), "{again:?}");
    assert!(st.scan.is_scanning(&dev(0)));
}

#[test]
fn a_finished_scan_starts_the_next_and_the_last_starts_the_build() {
    let mut st = approved(2);
    go(&mut st, SitemapMsg::SweepThenBuild(plans(2)));

    let fx = finish(&mut st, &report(0, 4, 0, false));
    assert!(scans(&fx), "{fx:?}");
    assert_eq!(grabs(&fx), 0);
    assert!(st.scan.is_scanning(&dev(1)));
    assert_eq!(st.sitemap.sweep.position(), Some((2, 2)));

    let fx = finish(&mut st, &report(1, 4, 0, false));
    assert!(!scans(&fx), "{fx:?}");
    assert_eq!(grabs(&fx), 2);
    assert!(!st.sitemap.sweep.is_active());
    assert_eq!(st.sitemap.sweep.note(), None);
}

#[test]
fn reaches_land_in_the_solved_site_with_their_words_and_carry_over() {
    let mut st = approved(2);
    go(&mut st, SitemapMsg::SweepThenBuild(plans(2)));
    finish(&mut st, &report(0, 4, 0, false));
    finish(&mut st, &report(1, 2, 2, false));
    // The solver builds the site; the sweep's ranges are put on it when it arrives.
    for i in 0..2 {
        run(
            &mut st,
            SitemapMsg::Grabbed {
                cam: key(i),
                frames: Frames::Day,
            },
        );
    }
    let mut last = Vec::new();
    for i in 0..2 {
        last = run(
            &mut st,
            SitemapMsg::Analysed {
                cam: key(i),
                analysis: Some(analysis(i)),
            },
        );
    }
    run(&mut st, SitemapMsg::Solved(Box::new(site_from(&last))));
    let site = st.sitemap.site.clone().expect("a map");

    let good = site.reach.get(&key(0)).expect("a reach");
    assert_eq!(good.label(), ConfidenceLabel::Good);
    // Home sits at yaw 10, so -30..170 becomes -40..160.
    assert_eq!((good.from_deg, good.to_deg), (-40.0, 160.0));
    let rough = site.reach.get(&key(1)).expect("a reach");
    assert_eq!(rough.label(), ConfidenceLabel::Low);

    // A build without a sweep keeps what the last sweep learned.
    let again = solved_site(&mut st, 2);
    assert_eq!(again.reach.len(), 2);
    assert_eq!(again.reach.get(&key(0)), Some(good));
}

#[test]
fn a_cut_scan_is_at_best_fair() {
    let mut st = approved(1);
    go(&mut st, SitemapMsg::SweepThenBuild(plans(1)));
    finish(&mut st, &report(0, 4, 0, true));
    let reaches = st.sitemap.sweep.take_reaches();
    assert_eq!(
        reaches.get(&key(0)).map(|r| r.label()),
        Some(ConfidenceLabel::Fair)
    );
}

#[test]
fn a_scan_without_a_usable_stitch_is_noted_and_the_sweep_goes_on() {
    let mut st = approved(2);
    go(&mut st, SitemapMsg::SweepThenBuild(plans(2)));
    let mut rep = report(0, 4, 0, false);
    rep.stitch = None;
    let fx = finish(&mut st, &rep);
    assert!(scans(&fx), "the second camera is swept: {fx:?}");
    assert_eq!(grabs(&fx), 0);
    assert_eq!(st.sitemap.sweep.note(), Some(Fallback::Failed));
    assert!(st.sitemap.sweep.take_reaches().is_empty());
    let fx = finish(&mut st, &report(1, 4, 0, false));
    assert_eq!(grabs(&fx), 2);
    assert_eq!(st.sitemap.sweep.note(), Some(Fallback::Failed));
}

#[test]
fn another_camera_finishing_a_scan_does_not_move_the_sweep() {
    let mut st = approved(2);
    go(&mut st, SitemapMsg::SweepThenBuild(plans(1)));
    let fx = scan_finished(&mut st, &report(1, 4, 0, false), Now::at(Instant::now()));
    assert!(!scans(&fx), "{fx:?}");
    assert_eq!(grabs(&fx), 0);
    assert_eq!(st.sitemap.sweep.current(), Some(&dev(0)));
}

#[test]
fn an_aborted_scan_through_the_reducer_is_noted_and_the_sweep_goes_on() {
    let mut st = approved(2);
    go(&mut st, SitemapMsg::SweepThenBuild(plans(2)));
    runner(
        &mut st,
        ScanInput::Abort(AbortReason::DeviceGone),
        Instant::now(),
    );
    let fx = wind_down(&mut st);
    assert!(
        fx.iter()
            .any(|e| matches!(e, Effect::Scan(ScanEffect::Finish { .. }))),
        "{fx:?}"
    );
    assert_eq!(grabs(&fx), 0, "the build waits: {fx:?}");
    assert!(st.scan.is_scanning(&dev(1)), "the second camera is swept");
    assert_eq!(
        st.sitemap.sweep.note(),
        Some(Fallback::Aborted(AbortReason::DeviceGone))
    );
}

#[test]
fn cancel_stops_the_scan_clears_the_queue_and_builds_from_stills() {
    let mut st = approved(2);
    go(&mut st, SitemapMsg::SweepThenBuild(plans(2)));
    let fx = go(&mut st, SitemapMsg::CancelBuild);
    assert_eq!(grabs(&fx), 0, "the camera goes home first");
    assert!(st.sitemap.sweep.is_active());
    let fx = wind_down(&mut st);
    assert_eq!(grabs(&fx), 2, "the stills build follows: {fx:?}");
    assert!(!st.sitemap.sweep.is_active());
    assert!(!st.scan.is_scanning(&dev(0)));
    assert!(!st.scan.is_scanning(&dev(1)));
    assert!(st.sitemap.build.is_busy());
}

#[test]
fn leaving_the_map_during_a_sweep_starts_no_other_camera() {
    let mut st = approved(2);
    go(&mut st, SitemapMsg::SweepThenBuild(plans(2)));
    assert!(go(&mut st, SitemapMsg::MapHidden).is_empty());
    assert!(st.scan.is_scanning(&dev(0)));
    let fx = finish(&mut st, &report(0, 4, 0, false));
    assert!(!scans(&fx), "{fx:?}");
    assert_eq!(grabs(&fx), 2);
    assert!(!st.sitemap.sweep.is_active());
}

#[test]
fn closing_the_app_during_a_sweep_starts_no_build() {
    let mut st = approved(1);
    go(&mut st, SitemapMsg::SweepThenBuild(plans(1)));
    runner(
        &mut st,
        ScanInput::Abort(AbortReason::Shutdown),
        Instant::now(),
    );
    let fx = wind_down(&mut st);
    assert_eq!(grabs(&fx), 0, "{fx:?}");
    assert!(!st.sitemap.sweep.is_active());
    assert!(!st.sitemap.build.is_busy());
}

#[test]
fn a_read_only_map_starts_no_sweep() {
    let mut st = approved(1);
    st.sitemap.read_only = true;
    let fx = go(&mut st, SitemapMsg::SweepThenBuild(plans(1)));
    assert!(fx.is_empty(), "{fx:?}");
    assert!(!st.scan.is_scanning(&dev(0)));
}

mod fov;
