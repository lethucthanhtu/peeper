//! The check after the stitch: only a picture taken at home says the camera is home, and
//! whatever the check says, the scan stays done. Runs on the fake camera.

use std::time::Duration;

use camdeck_pano::manifest::Outcome;

use super::super::{AbortReason, HomeCheck, ScanAction, ScanBudget, ScanInput, ScanReport};
use super::sim::{Sim, camera, preset_plan};

/// A scan of two stops, run up to the first action `stop` picks, which is not run yet.
fn up_to(stop: impl FnMut(&ScanAction) -> bool) -> (Sim, ScanAction) {
    let mut sim = Sim::new(camera(None));
    sim.start(preset_plan(&[1, 2]));
    let pending = sim.run_until(stop).expect_err("stops before the end");
    (sim, *pending)
}

fn checking() -> (Sim, ScanAction) {
    up_to(|a| matches!(a, ScanAction::CheckHome { .. }))
}

fn report_of(actions: &[ScanAction]) -> &ScanReport {
    let report = actions.iter().find_map(|a| match a {
        ScanAction::Finished(r) => Some(r),
        _ => None,
    });
    report.expect("the scan ended")
}

fn checks(sim: &Sim) -> usize {
    let check = |a: &&ScanAction| matches!(a, ScanAction::CheckHome { .. });
    sim.seen.iter().filter(check).count()
}

fn user_move() -> AbortReason {
    AbortReason::UserMove {
        same_camera: true,
        moves_camera: true,
    }
}

#[test]
fn the_check_decides_what_is_reported_and_the_scan_stays_done() {
    for (check, parked) in [
        (HomeCheck::Home, Some(true)),
        (HomeCheck::Elsewhere, Some(false)),
        (HomeCheck::Unknown, None),
    ] {
        let mut sim = Sim::new(camera(None));
        sim.home_check = check;
        sim.start(preset_plan(&[1, 2]));
        let report = sim.run();
        assert_eq!(report.parked, parked, "{check:?}");
        assert!(report.home_answered);
        assert_eq!(report.outcome, Outcome::Done);
        assert_eq!(report.frames.len(), 2);
        assert!(report.stitch.is_some());
    }
}

#[test]
fn the_check_uses_a_picture_from_after_the_way_home() {
    let (sim, pending) = checking();
    let (_, answered) = *sim.spans.last().expect("a park");
    let sent = sim.spans.last().expect("a park").0;
    let ScanAction::CheckHome { not_before } = pending else {
        panic!("{pending:?}");
    };
    // The sim's clock is `now`; go back from it to the time the park answered.
    let answered_at = sim.now() - (sim.cam.now() - answered);
    assert_eq!(not_before, answered_at + ScanBudget::HOME_SETTLE);
    assert!(ScanBudget::HOME_SETTLE >= Duration::from_secs(4));
    assert!(answered > sent);
}

#[test]
fn the_check_moves_nothing() {
    let (mut sim, pending) = checking();
    let (moves, seen) = (sim.camera_moves(), sim.seen.len());
    assert!(sim.exec(pending).is_none());
    assert_eq!(sim.run().parked, Some(true));
    assert_eq!(sim.camera_moves(), moves);
    let more = &sim.seen[seen..];
    assert!(
        more.iter().all(|a| matches!(a, ScanAction::Finished(_))),
        "{more:?}"
    );
}

#[test]
fn a_failed_way_home_is_not_checked() {
    let (mut sim, _) = up_to(|a| matches!(a, ScanAction::Park { .. }));
    sim.feed(ScanInput::ParkFailed);
    let report = sim.run();
    assert_eq!(checks(&sim), 0);
    assert_eq!(report.parked, Some(false));
    assert!(!report.home_answered);
    assert_eq!(report.outcome, Outcome::Done);
}

#[test]
fn a_failed_stitch_leaves_the_return_unconfirmed() {
    let mut sim = Sim::new(camera(None));
    sim.stitch_fails = true;
    sim.start(preset_plan(&[1, 2]));
    let report = sim.run();
    assert_eq!(checks(&sim), 0);
    assert_eq!((report.parked, report.home_answered), (None, true));
}

#[test]
fn a_move_by_hand_during_the_stitch_skips_the_check() {
    let (mut sim, pending) = up_to(|a| matches!(a, ScanAction::Stitch));
    assert!(sim.feed(ScanInput::Abort(user_move())).is_empty());
    sim.exec(pending);
    let report = sim.run();
    assert_eq!(checks(&sim), 0);
    assert_eq!((report.outcome, report.parked), (Outcome::Done, None));
}

#[test]
fn whatever_ends_the_check_stops_the_helper_and_keeps_the_scan() {
    for reason in [
        AbortReason::Stopped,
        AbortReason::Shutdown,
        AbortReason::DeviceGone,
        user_move(),
    ] {
        let (mut sim, _) = checking();
        let actions = sim.feed(ScanInput::Abort(reason));
        assert_eq!(actions.first(), Some(&ScanAction::CancelHelper));
        let report = report_of(&actions);
        assert_eq!(report.outcome, Outcome::Done, "{reason:?}");
        assert_eq!(report.parked, None, "{reason:?}");
        assert!(report.stitch.is_some());
        assert!(!sim.ctl.is_active());
        assert!(
            sim.feed(ScanInput::HomeChecked(HomeCheck::Home)).is_empty(),
            "a late answer says nothing"
        );
    }
}

#[test]
fn an_alarm_does_not_end_the_check() {
    let (mut sim, pending) = checking();
    let actions = sim.feed(ScanInput::Abort(AbortReason::DetectorEvent));
    assert!(actions.is_empty(), "{actions:?}");
    sim.exec(pending);
    assert_eq!(sim.run().parked, Some(true));
}

#[test]
fn a_check_that_never_answers_ends_by_itself() {
    let (mut sim, _) = checking();
    let started = sim.now();
    // The pending check is dropped, so only the timer is left.
    let report = sim.run();
    assert_eq!(sim.now() - started, ScanBudget::HOME_CHECK);
    assert_eq!((report.outcome, report.parked), (Outcome::Done, None));
    assert!(sim.seen.contains(&ScanAction::CancelHelper));
}
