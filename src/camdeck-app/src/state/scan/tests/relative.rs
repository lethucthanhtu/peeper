//! Relative timed sweeps: 360 degree closure and end stops.

use camdeck_pano::manifest::{Anchor, Outcome};
use camdeck_pano::synth::FakeCommand;

use super::super::ScanBudget;
use super::sim::{HOME_NAME, Sim, camera, relative_plan};

#[test]
fn a_full_turn_closes_and_parks() {
    let mut sim = Sim::new(camera(None));
    sim.start(relative_plan(1, Vec::new()));
    let report = sim.run();
    assert_eq!(report.outcome, Outcome::Done);
    assert!(!report.budget_cut);
    assert!(report.moves <= ScanBudget::MOVES_PER_SCAN);
    let n = report.frames.len();
    assert!((6..=13).contains(&n), "{n} frames for a 360 degree turn");
    assert!(matches!(report.frames[0].anchor, Anchor::Preset(1)));
    for frame in &report.frames[1..] {
        assert!(
            matches!(frame.anchor, Anchor::Pulses { .. }),
            "{:?}",
            frame.anchor
        );
        assert!(frame.pulse.is_some());
    }
    let last = sim.cam.log().pop().map(|c| c.command);
    assert_eq!(last, Some(FakeCommand::GotoPreset(HOME_NAME.into())));
}

#[test]
fn an_end_stop_turns_back_through_home() {
    let mut sim = Sim::new(camera(Some((-50.0, 70.0))));
    sim.start(relative_plan(1, Vec::new()));
    let report = sim.run();
    assert_eq!(report.outcome, Outcome::Done);
    assert!(report.moves <= ScanBudget::MOVES_PER_SCAN);
    let log = sim.cam.log();
    let gotos: Vec<_> = log
        .iter()
        .enumerate()
        .filter(|(_, c)| matches!(c.command, FakeCommand::GotoPreset(_)))
        .map(|(i, _)| i)
        .collect();
    assert!(
        gotos.len() >= 3,
        "home, back to home at the end stop, park: {gotos:?}"
    );
    assert!(gotos[1] < log.len() - 1, "a return to home mid-sweep");
}

#[test]
fn skipped_steps_save_no_frame() {
    let mut full = Sim::new(camera(None));
    full.start(relative_plan(1, Vec::new()));
    let all = full.run().frames.len();
    let mut sim = Sim::new(camera(None));
    sim.start(relative_plan(1, vec![2]));
    let report = sim.run();
    assert_eq!(report.outcome, Outcome::Done);
    assert!(report.skipped_steps.contains(&2));
    assert_eq!(report.frames.len(), all - 1);
}
