//! Every abort source of ADR-0046 section 2 and ADR-0064 point 10.

use camdeck_pano::manifest::Outcome;
use camdeck_pano::synth::FakeCommand;

use super::super::{AbortReason, SaveFailure, ScanAction, ScanInput, ScanReport};
use super::sim::{HOME_NAME, Sim, camera, preset_plan};

fn is_capture(a: &ScanAction) -> bool {
    matches!(a, ScanAction::Capture { .. })
}

/// Runs a four-stop preset scan to the first capture of its second frame, aborts with
/// `reason`, and runs it out.
fn abort_at_second_capture(reason: AbortReason) -> (Sim, ScanReport, usize) {
    let mut sim = Sim::new(camera(None));
    sim.start(preset_plan(&[1, 2, 3, 4]));
    let mut saves = 0;
    let pending = sim
        .run_until(|a| {
            saves += usize::from(matches!(a, ScanAction::Save(_)));
            saves == 1 && is_capture(a)
        })
        .expect_err("stops at the second frame");
    let moves_before = sim.camera_moves();
    let actions = sim.feed(ScanInput::Abort(reason));
    let report = match actions.iter().find_map(|a| match a {
        ScanAction::Finished(r) => Some(r.clone()),
        _ => None,
    }) {
        Some(report) => report,
        None => {
            // The stale capture is answered and ignored, then the park follows.
            sim.exec(*pending);
            sim.run()
        }
    };
    (sim, report, moves_before)
}

fn assert_parked(sim: &Sim) {
    let last = sim.cam.log().pop().map(|c| c.command);
    assert_eq!(last, Some(FakeCommand::GotoPreset(HOME_NAME.into())));
}

#[test]
fn each_abort_parks_and_reports_its_reason() {
    for reason in [
        AbortReason::UserMove {
            same_camera: false,
            moves_camera: true,
        },
        AbortReason::Stopped,
        AbortReason::DeviceGone,
        AbortReason::EcoPaused,
        AbortReason::StreamLost,
        AbortReason::DetectorEvent,
        AbortReason::RecordingStarted,
    ] {
        let (sim, report, before) = abort_at_second_capture(reason);
        assert_eq!(report.outcome, Outcome::Aborted, "{reason:?}");
        assert_eq!(report.abort_reason, Some(reason));
        assert_eq!(report.frames.len(), 1, "{reason:?}");
        assert_eq!(
            sim.camera_moves(),
            before + 1,
            "{reason:?}: only the park follows"
        );
        assert_parked(&sim);
        assert!(!report.park_skipped);
        assert!(!sim.ctl.is_active());
    }
}

#[test]
fn a_user_move_on_the_scanning_camera_wins_and_the_park_is_skipped() {
    let reason = AbortReason::UserMove {
        same_camera: true,
        moves_camera: true,
    };
    let (sim, report, before) = abort_at_second_capture(reason);
    assert_eq!(report.outcome, Outcome::Aborted);
    assert_eq!(report.abort_reason, Some(reason));
    assert!(report.park_skipped);
    assert_eq!(sim.camera_moves(), before, "no move after the user's");
}

#[test]
fn a_user_move_during_a_scan_move_still_skips_the_park() {
    let mut sim = Sim::new(camera(None));
    sim.start(preset_plan(&[1, 2, 3]));
    let mut moves = 0;
    let pending = sim
        .run_until(|a| {
            moves += usize::from(matches!(a, ScanAction::Move(_)));
            moves == 2
        })
        .expect_err("stops at the second move");
    let actions = sim.feed(ScanInput::Abort(AbortReason::UserMove {
        same_camera: true,
        moves_camera: true,
    }));
    assert!(matches!(actions.last(), Some(ScanAction::Finished(_))));
    while sim
        .next_action()
        .is_some_and(|a| !matches!(a, ScanAction::Finished(_)))
    {}
    // The move reply comes late and changes nothing.
    sim.exec(*pending);
    assert!(!sim.ctl.is_active());
    let late = sim.next_action();
    assert!(late.is_none(), "{late:?}");
}

#[test]
fn stop_during_a_move_waits_for_it_then_parks() {
    let mut sim = Sim::new(camera(None));
    sim.start(preset_plan(&[1, 2, 3]));
    let pending = sim
        .run_until(|a| matches!(a, ScanAction::Move(_)))
        .expect_err("stops at the first move");
    let actions = sim.feed(ScanInput::Abort(AbortReason::Stopped));
    assert!(
        actions.is_empty(),
        "nothing until the move replies: {actions:?}"
    );
    sim.exec(*pending);
    let report = sim.run();
    assert_eq!(report.abort_reason, Some(AbortReason::Stopped));
    assert_parked(&sim);
    let (_, done) = sim.spans[0];
    assert!(sim.spans[1].0 >= done + super::super::ScanBudget::COOLDOWN);
}

#[test]
fn shutdown_sends_the_park_without_waiting() {
    let mut sim = Sim::new(camera(None));
    sim.start(preset_plan(&[1, 2, 3]));
    sim.run_until(is_capture).expect_err("stops at a capture");
    let actions = sim.feed(ScanInput::Abort(AbortReason::Shutdown));
    let park = ScanAction::Park {
        home: camdeck_core::ids::PresetId::new("1"),
        fire_and_forget: true,
    };
    assert_eq!(actions.first(), Some(&park));
    assert!(matches!(actions.last(), Some(ScanAction::Finished(_))));
    assert!(!sim.ctl.is_active());
}

#[test]
fn two_move_errors_in_a_row_abort() {
    let mut sim = Sim::new(camera(None));
    sim.move_results = [true, false, false].into();
    sim.start(preset_plan(&[1, 2, 3, 4]));
    let report = sim.run();
    assert_eq!(report.outcome, Outcome::Aborted);
    assert_eq!(report.abort_reason, Some(AbortReason::MoveErrors));
    assert_parked(&sim);
}

#[test]
fn one_move_error_skips_the_stop_and_goes_on() {
    let mut sim = Sim::new(camera(None));
    sim.move_results = [true, false, true, false, true].into();
    sim.start(preset_plan(&[1, 2, 3, 4]));
    let report = sim.run();
    assert_eq!(report.outcome, Outcome::Done);
    assert_eq!(report.skipped_steps, vec![2, 4]);
    assert_eq!(report.frames.len(), 2);
}

#[test]
fn stream_down_for_ten_seconds_aborts() {
    let mut sim = Sim::new(camera(None));
    sim.start(preset_plan(&[1, 2, 3, 4]));
    let pending = sim.run_until(is_capture).expect_err("stops at a capture");
    sim.feed(ScanInput::StreamDown);
    sim.exec(*pending);
    let report = sim.run();
    assert_eq!(report.abort_reason, Some(AbortReason::StreamLost));
    assert_parked(&sim);
}

#[test]
fn a_stream_that_comes_back_does_not_abort() {
    let mut sim = Sim::new(camera(None));
    sim.start(preset_plan(&[1, 2, 3, 4]));
    let pending = sim.run_until(is_capture).expect_err("stops at a capture");
    sim.feed(ScanInput::StreamDown);
    sim.feed(ScanInput::StreamUp);
    sim.exec(*pending);
    let report = sim.run();
    assert_eq!(report.outcome, Outcome::Done, "{:?}", report.abort_reason);
}

#[test]
fn no_fresh_frame_twice_aborts() {
    let mut sim = Sim::new(camera(None));
    sim.capture_failures = 2;
    sim.start(preset_plan(&[1, 2]));
    let report = sim.run();
    assert_eq!(report.abort_reason, Some(AbortReason::StreamLost));
    assert!(report.frames.is_empty());
}

#[test]
fn privacy_or_storage_failure_aborts_with_no_frame() {
    for (why, reason) in [
        (SaveFailure::Privacy, AbortReason::PrivacyUnavailable),
        (SaveFailure::Storage, AbortReason::StorageFailed),
    ] {
        let mut sim = Sim::new(camera(None));
        sim.save_failure = Some(why);
        sim.start(preset_plan(&[1, 2]));
        let report = sim.run();
        assert_eq!(report.abort_reason, Some(reason));
        assert!(report.frames.is_empty());
        assert_parked(&sim);
    }
}

#[test]
fn stitching_ignores_camera_aborts_but_stop_cancels_it() {
    for (reason, cancels) in [
        (AbortReason::DetectorEvent, false),
        (
            AbortReason::UserMove {
                same_camera: true,
                moves_camera: true,
            },
            false,
        ),
        (AbortReason::Stopped, true),
    ] {
        let mut sim = Sim::new(camera(None));
        sim.start(preset_plan(&[1, 2]));
        let pending = sim
            .run_until(|a| matches!(a, ScanAction::Stitch))
            .expect_err("stops at the stitch");
        let actions = sim.feed(ScanInput::Abort(reason));
        if cancels {
            assert_eq!(actions.first(), Some(&ScanAction::CancelStitch));
            assert!(!sim.ctl.is_active());
        } else {
            assert!(actions.is_empty(), "{reason:?}");
            sim.exec(*pending);
            assert_eq!(sim.run().outcome, Outcome::Done);
        }
    }
}

#[test]
fn a_failed_stitch_reports_failed() {
    let mut sim = Sim::new(camera(None));
    sim.stitch_fails = true;
    sim.start(preset_plan(&[1, 2]));
    let report = sim.run();
    assert_eq!(report.outcome, Outcome::Failed);
    assert_eq!(report.failure.as_deref(), Some("no overlap"));
    assert_eq!(report.frames.len(), 2, "frames stay for a later retry");
}

/// Runs a three-stop preset scan to its first save and aborts with `reason` there.
fn abort_while_saving(reason: AbortReason) -> (Sim, Vec<ScanAction>, ScanAction) {
    let mut sim = Sim::new(camera(None));
    sim.start(preset_plan(&[1, 2, 3]));
    let pending = sim
        .run_until(|a| matches!(a, ScanAction::Save(_)))
        .expect_err("stops at the first save");
    // A slow write: the cooldown since the move is over, so a park could go out at once.
    sim.advance(super::super::ScanBudget::COOLDOWN);
    let actions = sim.feed(ScanInput::Abort(reason));
    (sim, actions, *pending)
}

fn ends_or_parks(actions: &[ScanAction]) -> bool {
    actions
        .iter()
        .any(|a| matches!(a, ScanAction::Finished(_) | ScanAction::Park { .. }))
}

#[test]
fn a_stop_while_a_frame_is_written_keeps_the_frame_then_parks() {
    let (mut sim, actions, pending) = abort_while_saving(AbortReason::Stopped);
    assert!(
        !ends_or_parks(&actions),
        "the save answers first: {actions:?}"
    );
    sim.exec(pending);
    let report = sim.run();
    assert_eq!(report.abort_reason, Some(AbortReason::Stopped));
    assert_eq!(
        report.frames.len(),
        1,
        "the written frame is in the manifest"
    );
    assert_parked(&sim);
}

#[test]
fn a_save_that_fails_after_a_stop_still_parks() {
    let (mut sim, _, _) = abort_while_saving(AbortReason::Deadline);
    sim.feed(ScanInput::SaveFailed(SaveFailure::Storage));
    let report = sim.run();
    assert_eq!(report.abort_reason, Some(AbortReason::Deadline));
    assert!(report.frames.is_empty());
    assert_parked(&sim);
}

#[test]
fn a_user_move_while_a_frame_is_written_waits_for_it_and_skips_the_park() {
    let reason = AbortReason::UserMove {
        same_camera: true,
        moves_camera: true,
    };
    let (mut sim, actions, pending) = abort_while_saving(reason);
    assert!(!ends_or_parks(&actions), "{actions:?}");
    let before = sim.camera_moves();
    sim.exec(pending);
    let report = sim.run();
    assert!(report.park_skipped);
    assert_eq!(report.frames.len(), 1);
    assert_eq!(sim.camera_moves(), before, "no move after the user's");
}
