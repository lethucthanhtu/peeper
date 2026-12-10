//! Every budget of ADR-0046 section 2.

use std::time::{Duration, Instant};

use camdeck_pano::geom::Thumb;
use camdeck_pano::manifest::Outcome;
use camdeck_pano::synth::FakeCommand;

use super::super::{AbortReason, ScanAction, ScanBudget, ScanController, ScanInput, StartError};
use super::sim::{HOME_NAME, Sim, camera, device, preset_plan, relative_plan};

#[test]
fn preset_scan_visits_each_preset_parks_and_stitches() {
    let mut sim = Sim::new(camera(None));
    sim.start(preset_plan(&[1, 2, 3, 4]));
    let report = sim.run();
    assert_eq!(report.outcome, Outcome::Done);
    assert_eq!(report.frames.len(), 4);
    assert_eq!(report.moves, 5, "four stops and the park");
    assert_eq!(sim.camera_moves(), 5);
    assert!(report.stitch.is_some());
    let last = sim.cam.log().pop().map(|c| c.command);
    assert_eq!(last, Some(FakeCommand::GotoPreset(HOME_NAME.into())));
    assert!(!sim.ctl.is_active());
}

#[test]
fn fifteen_moves_per_scan_include_the_park() {
    // Two rows between end stops need far more than 15 moves.
    let mut sim = Sim::new(camera(Some((-50.0, 70.0))));
    sim.start(relative_plan(2, Vec::new()));
    let report = sim.run();
    assert!(report.budget_cut);
    assert_eq!(report.moves, ScanBudget::MOVES_PER_SCAN);
    assert_eq!(sim.camera_moves(), ScanBudget::MOVES_PER_SCAN as usize);
    let last = sim.cam.log().pop().map(|c| c.command);
    assert_eq!(
        last,
        Some(FakeCommand::GotoPreset(HOME_NAME.into())),
        "parks last"
    );
}

#[test]
fn forty_moves_per_hour_across_scans() {
    let mut sim = Sim::new(camera(None));
    let mut rejected = false;
    for _ in 0..20 {
        let actions = sim.start(preset_plan(&[1, 2, 3, 4]));
        if actions.contains(&ScanAction::Rejected(StartError::BudgetExhausted)) {
            rejected = true;
            break;
        }
        sim.run();
    }
    assert!(rejected, "the ledger stops new scans");
    let times = sim.move_times();
    assert!(times.len() <= ScanBudget::MOVES_PER_WINDOW);
    for (i, start) in times.iter().enumerate() {
        let in_window = times[i..]
            .iter()
            .filter(|t| **t < *start + ScanBudget::LEDGER_WINDOW)
            .count();
        assert!(in_window <= ScanBudget::MOVES_PER_WINDOW);
    }
    sim.advance(ScanBudget::LEDGER_WINDOW);
    let actions = sim.start(preset_plan(&[1, 2]));
    assert!(
        actions.contains(&ScanAction::Started),
        "room again after an hour"
    );
}

#[test]
fn deadline_aborts_but_the_park_still_goes_out() {
    let mut sim = Sim::new(camera(None));
    sim.goto_time = Duration::from_secs(100);
    sim.start(preset_plan(&[1, 2, 3, 4]));
    let report = sim.run();
    assert_eq!(report.outcome, Outcome::Aborted);
    assert_eq!(report.abort_reason, Some(AbortReason::Deadline));
    let log = sim.cam.log();
    let park = log.last().expect("a park");
    assert_eq!(park.command, FakeCommand::GotoPreset(HOME_NAME.into()));
    assert!(
        park.at > ScanBudget::DEADLINE,
        "the park is allowed past the deadline"
    );
}

#[test]
fn three_second_cooldown_between_moves() {
    let mut sim = Sim::new(camera(None));
    // The second stop fails fast; the next move still waits the cooldown.
    sim.move_results = [true, false].into();
    sim.start(preset_plan(&[1, 2, 3, 4]));
    let report = sim.run();
    assert_eq!(report.outcome, Outcome::Done);
    assert_eq!(report.skipped_steps, vec![2]);
    for pair in sim.spans.windows(2) {
        let (prev_done, next_sent) = (pair[0].1, pair[1].0);
        assert!(next_sent >= prev_done + ScanBudget::COOLDOWN, "{pair:?}");
    }
    // After the fast failure the next move waits exactly the cooldown.
    let (_, failed_at) = sim.spans[1];
    assert_eq!(sim.spans[2].0, failed_at + ScanBudget::COOLDOWN);
}

#[test]
fn frames_wait_the_settle_time_and_a_still_picture() {
    let mut sim = Sim::new(camera(None));
    sim.start(preset_plan(&[1, 2, 3]));
    let report = sim.run();
    for frame in &report.frames {
        // Settle, then one probe to see the picture is still.
        let wanted = (ScanBudget::SETTLE + ScanBudget::STABILITY_PROBE).as_millis();
        assert_eq!(u128::from(frame.settle_ms), wanted);
        assert!(!frame.unstable);
    }
}

fn noise_thumb(seed: u8) -> Thumb {
    let pixels = (0..160u32 * 90)
        .map(|i| {
            (i as u8)
                .wrapping_mul(31)
                .wrapping_add(seed.wrapping_mul(97))
        })
        .collect();
    Thumb::new(160, 90, pixels).expect("thumb")
}

#[test]
fn a_moving_picture_is_saved_as_unstable_after_the_stability_wait() {
    let mut ctl = ScanController::default();
    let t0 = Instant::now();
    let start = ScanInput::Start {
        device: device(),
        plan: preset_plan(&[2]),
    };
    let actions = ctl.step(t0, start);
    assert!(matches!(actions.last(), Some(ScanAction::Move(_))));
    let done = t0 + Duration::from_secs(1);
    let actions = ctl.step(done, ScanInput::MoveDone);
    let mut at = match actions.as_slice() {
        [ScanAction::Capture { not_before }] => *not_before,
        other => panic!("{other:?}"),
    };
    assert_eq!(at, done + ScanBudget::SETTLE);
    let mut seed = 0;
    let meta = loop {
        seed += 1;
        let actions = ctl.step(
            at,
            ScanInput::FrameReady {
                thumb: noise_thumb(seed),
            },
        );
        match actions.as_slice() {
            [ScanAction::Capture { not_before }] => at = *not_before,
            [ScanAction::Save(meta)] => break meta.clone(),
            other => panic!("{other:?}"),
        }
    };
    assert!(meta.unstable);
    let waited = ScanBudget::SETTLE + ScanBudget::STABILITY_EXTRA;
    assert_eq!(u128::from(meta.settle_ms), waited.as_millis());
}

#[test]
fn only_one_scan_at_a_time() {
    let mut sim = Sim::new(camera(None));
    sim.start(preset_plan(&[1, 2]));
    let second = sim.start(preset_plan(&[3, 4]));
    assert_eq!(second, vec![ScanAction::Rejected(StartError::Busy)]);
    assert_eq!(sim.run().outcome, Outcome::Done);
    assert!(
        sim.start(preset_plan(&[3, 4]))
            .contains(&ScanAction::Started)
    );
}
