//! The tile keeps its main stream for the check after the stitch, and gets the chosen stream
//! back however that check ends. No camera is involved.

use std::time::Instant;

use camdeck_core::caps::StreamId;
use camdeck_core::traits::PtzVelocity;

use super::super::reduce::reduce_at;
use super::super::{HomeCheck, ScanAction, ScanBudget, ScanEffect, ScanEvent, ScanInput};
use super::reducer::{finished, runner, scanning, switches};
use super::sim::{Sim, camera, device, preset_plan, stitch_result};
use crate::state::{AppState, Effect, Msg, PtzCmd, update};

/// A running scan whose camera was just sent home and has not answered yet.
fn parking() -> (AppState, Instant) {
    let (mut st, _) = scanning();
    let mut sim = Sim::new(camera(None));
    sim.start(preset_plan(&[2, 3]));
    let park = sim.run_until(|a| matches!(a, ScanAction::Park { .. }));
    park.expect_err("stops before the end");
    let now = sim.now();
    st.scan.controller = sim.ctl;
    (st, now)
}

/// The same scan, stitched, with its check running. The stream stayed as it was all the way.
fn checking() -> (AppState, Instant) {
    let (mut st, now) = parking();
    let fx = runner(&mut st, ScanInput::ParkDone, now);
    let stitch = |e: &Effect| matches!(e, Effect::Scan(ScanEffect::Stitch { seq: 1 }));
    assert!(fx.iter().any(stitch), "{fx:?}");
    assert_eq!(switches(&fx), [], "the stitch leaves the stream alone");

    let fx = runner(&mut st, ScanInput::StitchDone(stitch_result()), now);
    let check = |e: &Effect| matches!(e, Effect::Scan(ScanEffect::CheckHome { seq: 1, .. }));
    assert!(fx.iter().any(check), "{fx:?}");
    assert_eq!(switches(&fx), [], "the check needs the main stream");
    (st, now)
}

/// The scan ended with `fx`, and the tile got its chosen stream back once.
fn restored(st: &AppState, fx: &[Effect], how: &str) {
    assert!(finished(fx), "{how}: {fx:?}");
    assert_eq!(switches(fx), [StreamId::Sub], "{how}");
    assert_eq!(st.scan.restore_stream, None, "{how}");
}

#[test]
fn every_answer_of_the_check_gives_the_stream_back() {
    for said in [HomeCheck::Home, HomeCheck::Elsewhere, HomeCheck::Unknown] {
        let (mut st, now) = checking();
        let fx = runner(&mut st, ScanInput::HomeChecked(said), now);
        restored(&st, &fx, &format!("{said:?}"));
    }
}

#[test]
fn a_check_out_of_time_gives_the_stream_back() {
    let (mut st, now) = checking();
    let fx = runner(&mut st, ScanInput::Tick, now + ScanBudget::HOME_CHECK);
    restored(&st, &fx, "time limit");
}

#[test]
fn whatever_cuts_the_check_short_gives_the_stream_back() {
    let velocity = PtzVelocity::clamped(0.5, 0.0, 0.0);
    for (how, msg) in [
        ("stop", Msg::Scan(ScanEvent::Stop)),
        ("shutdown", Msg::Scan(ScanEvent::Shutdown)),
        ("move", Msg::Ptz(device(), PtzCmd::Move(velocity))),
        ("removed", Msg::RemoveCamera(device())),
    ] {
        let (mut st, _) = checking();
        let fx = update(&mut st, msg);
        restored(&st, &fx, how);
    }
}

#[test]
fn a_scan_whose_stitch_failed_gives_the_stream_back_without_a_check() {
    let (mut st, now) = parking();
    let fx = runner(&mut st, ScanInput::ParkDone, now);
    assert_eq!(switches(&fx), []);
    let fx = reduce_at(
        &mut st,
        ScanEvent::Runner {
            seq: 1,
            input: ScanInput::StitchFailed("no".into()),
        },
        now,
    );
    restored(&st, &fx, "stitch failed");
}
