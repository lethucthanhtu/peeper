//! A manual PTZ command on a camera cancels sending it home after a crash.

use camdeck_core::ids::PresetId;

use super::auto_scan::{T0, ptz, records};
use super::auto_scan_start::{answer, of, open, saved, send, show};
use super::recovery::{acknowledge, crashed, restart, sent};
use super::*;

/// Someone uses the PTZ panel, through the whole reducer.
fn manual(st: &mut AppState, n: u8, cmd: PtzCmd) -> Vec<Effect> {
    crate::state::update(st, Msg::Ptz(dev(n), cmd))
}

/// The records were read while the Map was closed.
fn read(n: u8) -> AppState {
    let mut st = ptz(n);
    let file = records(&[(0, crashed())]);
    send(&mut st, SitemapMsg::ScansLoaded(file), T0);
    st
}

fn loads(fx: &[Effect]) -> usize {
    let load = |e: &&Effect| matches!(e, Effect::Sitemap(SitemapEffect::LoadScans));
    fx.iter().filter(load).count()
}

fn commands(fx: &[Effect]) -> usize {
    fx.iter().filter(|e| matches!(e, Effect::Ptz(..))).count()
}

fn goto() -> PtzCmd {
    PtzCmd::Goto(PresetId::new("2"))
}

#[test]
fn a_manual_command_on_the_camera_cancels_it_for_good() {
    for cmd in [goto(), PtzCmd::Stop] {
        let mut st = read(1);
        let fx = manual(&mut st, 0, cmd);
        assert!(saved(&fx).expect("a save").0.0[&key(0)].home_settled);
        assert!(show(&mut st, T0).is_empty());
        let (_, fx) = restart(&st);
        assert!(fx.is_empty(), "{fx:?}");
    }
}

#[test]
fn a_command_on_another_camera_does_not_cancel_it() {
    let mut st = read(2);
    assert!(saved(&manual(&mut st, 1, goto())).is_none());
    let fx = show(&mut st, T0);
    assert_eq!(sent(&answer(&mut st, &fx, true)).len(), 1);
}

#[test]
fn a_rename_moves_nothing_and_does_not_cancel_it() {
    let mut st = read(1);
    let rename = PtzCmd::RenamePreset {
        preset: PresetId::new("2"),
        name: "Gate".to_owned(),
    };
    manual(&mut st, 0, rename);
    assert!(!of(&st, 0).expect("a record").home_settled);
}

#[test]
fn only_the_first_command_of_a_session_asks_for_the_records() {
    let mut st = ptz(2);
    let first = manual(&mut st, 0, goto());
    assert_eq!(loads(&first), 1);
    // The command goes out with the request, not after its answer.
    assert_eq!(commands(&first), 1);
    for n in [0, 1] {
        let later = manual(&mut st, n, goto());
        assert_eq!((loads(&later), commands(&later)), (0, 1));
    }
    send(&mut st, SitemapMsg::ScansLoaded(records(&[])), T0);
    assert_eq!(loads(&manual(&mut st, 0, goto())), 0);
}

#[test]
fn a_command_before_the_records_were_read_cancels_it_for_that_camera_only() {
    let mut st = ptz(2);
    manual(&mut st, 0, goto());
    let file = records(&[(0, crashed()), (1, crashed())]);
    let fx = send(&mut st, SitemapMsg::ScansLoaded(file), T0);
    let kept = saved(&fx).expect("a save").0;
    assert!(kept.0[&key(0)].home_settled);
    assert!(!kept.0[&key(1)].home_settled);
    let fx = show(&mut st, T0);
    let fx = answer(&mut st, &fx, true);
    assert_eq!(
        sent(&fx).iter().map(|s| &s.0).collect::<Vec<_>>(),
        [&dev(1)]
    );
}

#[test]
fn records_that_arrive_while_the_map_is_closed_move_nothing() {
    let mut st = ptz(3);
    manual(&mut st, 0, goto());
    // Camera 1 has to go home, camera 2 was never scanned and is due.
    let file = records(&[(0, crashed()), (1, crashed())]);
    let fx = send(&mut st, SitemapMsg::ScansLoaded(file), T0);
    let fx_after = answer(&mut st, &fx, true);
    for fx in [fx, fx_after] {
        assert_eq!(sent(&fx), []);
        let only_saves = |e: &Effect| matches!(e, Effect::Sitemap(SitemapEffect::SaveScans { .. }));
        assert!(fx.iter().all(only_saves), "{fx:?}");
    }
    assert!(!st.scan.controller.is_active());
}

#[test]
fn a_command_while_the_try_is_saved_sends_nothing() {
    let (mut st, fx) = open(1, &[(0, crashed())]);
    manual(&mut st, 0, goto());
    let fx = answer(&mut st, &fx, true);
    assert_eq!(sent(&fx), []);
    assert!(of(&st, 0).expect("a record").home_settled);
}

#[test]
fn a_command_while_the_try_is_saved_still_counts_after_the_map_was_left() {
    let (mut st, fx) = open(1, &[(0, crashed())]);
    manual(&mut st, 0, goto());
    send(&mut st, SitemapMsg::MapHidden, T0);
    assert_eq!(sent(&answer(&mut st, &fx, true)), []);

    let fx = show(&mut st, T0);
    assert!(fx.is_empty(), "{fx:?}");
    assert!(of(&st, 0).expect("a record").home_settled);
    let (_, fx) = restart(&st);
    assert!(fx.is_empty(), "{fx:?}");
}

#[test]
fn a_command_during_the_way_home_leaves_the_return_unconfirmed() {
    let (mut st, fx) = open(1, &[(0, crashed())]);
    let fx = answer(&mut st, &fx, true);
    manual(&mut st, 0, goto());
    acknowledge(&mut st, &fx);
    assert_eq!(of(&st, 0).expect("a record").parked, None);
}

/// Whether the send-home of `fx` was told not to go out any more.
fn is_cancelled(fx: &[Effect]) -> bool {
    let flag = fx.iter().find_map(|e| match e {
        Effect::Sitemap(SitemapEffect::SendHome { cancelled, .. }) => Some(cancelled),
        _ => None,
    });
    flag.expect("a send-home").is_set()
}

#[test]
fn any_command_on_the_camera_cancels_a_send_home_that_is_on_its_way() {
    let id = || PresetId::new("2");
    let point = PtzCmd::Point { x: 0.5, y: 0.5 };
    let save = PtzCmd::SavePreset(None);
    for cmd in [
        goto(),
        PtzCmd::Stop,
        point,
        save,
        PtzCmd::DeletePreset(id()),
    ] {
        let what = format!("{cmd:?}");
        let (mut st, fx) = open(1, &[(0, crashed())]);
        let fx = answer(&mut st, &fx, true);
        assert!(!is_cancelled(&fx), "{what}");
        manual(&mut st, 0, cmd);
        assert!(is_cancelled(&fx), "{what}");

        // It is still answered: nothing stays busy, and there is no second try.
        assert!(st.sitemap.recovery.is_busy(), "{what}");
        acknowledge(&mut st, &fx);
        assert!(!st.sitemap.recovery.is_busy(), "{what}");
        assert_eq!(sent(&show(&mut st, T0)), [], "{what}");
        assert_eq!(sent(&restart(&st).1), [], "{what}");
    }
}

#[test]
fn a_command_on_another_camera_does_not_cancel_a_send_home_that_is_on_its_way() {
    let (mut st, fx) = open(2, &[(0, crashed())]);
    let fx = answer(&mut st, &fx, true);
    manual(&mut st, 1, goto());
    assert!(!is_cancelled(&fx));
}
