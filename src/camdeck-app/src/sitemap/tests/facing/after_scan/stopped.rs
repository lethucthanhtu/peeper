//! A recall of a preset that was stopped before the camera arrived proves nothing about where
//! the camera looks.

use std::time::Duration;

use super::*;

/// A recall of `preset` settled long before now, but `cmd` ran three seconds after it started.
fn goto_then(st: &mut AppState, preset: &str, cmd: PtzCmd) {
    goto(st, preset, long_ago());
    observe_at(st, &ptz(0, cmd), long_ago() + Duration::from_secs(3));
}

fn zero_move() -> PtzCmd {
    PtzCmd::Move(PtzVelocity::default())
}

fn source(st: &AppState) -> Option<FacingSource> {
    facing_of(st).heading().map(|h| h.source)
}

/// Nothing is known, and pans read from here on are no anchor.
fn assert_lost(st: &mut AppState, why: &str) {
    assert_eq!(facing_of(st), Facing::Unknown, "{why}");
    pan(st, 0.3);
    pan(st, 0.6);
    assert_eq!(facing_of(st), Facing::Unknown, "{why}: no anchor");
}

#[test]
fn a_goto_home_stopped_midway_is_no_proof_of_the_return() {
    let mut st = restarted(lost_record());
    goto_then(&mut st, "1", PtzCmd::Stop);
    assert_lost(&mut st, "stopped");
    goto(&mut st, "1", long_ago());
    assert!(faces_home(&st), "a later recall settled");
}

#[test]
fn a_goto_to_another_preset_stopped_midway_does_not_give_its_heading() {
    let mut st = restarted(lost_record());
    place_preset(&mut st, 2, 70.0);
    goto_then(&mut st, "2", PtzCmd::Stop);
    assert_lost(&mut st, "stopped");
    goto(&mut st, "2", long_ago());
    assert_eq!(source(&st), Some(FacingSource::Preset(2)));
}

#[test]
fn a_move_without_speed_midway_is_a_stop() {
    for preset in ["1", "2"] {
        let mut st = restarted(lost_record());
        place_preset(&mut st, 2, 70.0);
        goto_then(&mut st, preset, zero_move());
        assert_lost(&mut st, preset);
    }
}

#[test]
fn a_stop_after_the_goto_settled_changes_nothing() {
    for cmd in [PtzCmd::Stop, zero_move()] {
        let mut st = restarted(lost_record());
        place_preset(&mut st, 2, 70.0);
        let start = long_ago();
        for (preset, there) in [("1", FacingSource::Stored), ("2", FacingSource::Preset(2))] {
            goto(&mut st, preset, start);
            observe_at(&mut st, &ptz(0, cmd.clone()), start + SETTLE_TIMEOUT);
            assert_eq!(source(&st), Some(there), "{cmd:?}");
        }
    }
}

#[test]
fn a_preset_edit_midway_changes_nothing() {
    let preset = PresetId::new("4");
    for cmd in [
        PtzCmd::SavePreset(None),
        PtzCmd::RenamePreset {
            preset: preset.clone(),
            name: "Gate".into(),
        },
        PtzCmd::DeletePreset(preset),
    ] {
        let mut st = restarted(lost_record());
        goto_then(&mut st, "1", cmd.clone());
        assert!(faces_home(&st), "{cmd:?}");
    }
}

#[test]
fn a_return_confirmed_after_the_stop_gives_the_home_heading() {
    let mut st = restarted(lost_record());
    goto_then(&mut st, "1", PtzCmd::Stop);
    set_record(&mut st, record(ScanState::Failed, 3, Some(true)));
    assert!(faces_home(&st));
}

#[test]
fn a_return_confirmed_before_the_stopped_goto_does_not_count() {
    let mut st = restarted(record(ScanState::Done, 3, Some(true)));
    place_preset(&mut st, 1, 70.0);
    goto_then(&mut st, "1", PtzCmd::Stop);
    assert_lost(&mut st, "stopped");
}

#[test]
fn a_stop_before_the_records_were_read_counts_too() {
    for last in [lost_record(), record(ScanState::Done, 3, Some(true))] {
        let mut st = opened();
        goto_then(&mut st, "1", PtzCmd::Stop);
        read_records(&mut st, Some(last));
        assert_lost(&mut st, "stopped");
    }
}

#[test]
fn a_late_record_says_nothing_about_a_stopped_manual_move() {
    let mut st = built_ptz();
    scan_moves(&mut st);
    manual_move(&mut st);
    observe_at(&mut st, &ptz(0, PtzCmd::Stop), Instant::now());
    set_record(&mut st, record(ScanState::Done, 4, Some(true)));
    assert_eq!(facing_of(&st), Facing::Unknown);
}

#[test]
fn a_camera_no_scan_turned_is_drawn_from_its_preset_views_only() {
    let mut st = built_ptz();
    read_records(&mut st, None);
    goto(&mut st, "1", long_ago());
    assert_eq!(facing_of(&st), Facing::Unknown, "the map has no preset 1");

    place_preset(&mut st, 1, 70.0);
    assert_eq!(source(&st), Some(FacingSource::Preset(1)));
    goto_then(&mut st, "1", PtzCmd::Stop);
    assert_eq!(source(&st), Some(FacingSource::Preset(1)));
}
