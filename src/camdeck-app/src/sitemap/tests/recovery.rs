//! Sending a camera home that a crash left turned away: when, where to, and only once.

use camdeck_core::ids::PresetId;

use super::auto_scan::{T0, ptz, record, records};
use super::auto_scan_start::{answer, of, open, production_sources, saved, send, show};
use super::sweep::scans;
use super::*;
use crate::state::scan::{ScanEvent, ScanOrigin, StartError};

/// The preset the crashed scan started from; not the first one, which is "1".
const HOME: &str = "3";

/// What a crash leaves: a scan that started just now and never ended.
pub(super) fn crashed() -> ScanRecord {
    ScanRecord {
        moves: 0,
        parked: None,
        home: Some(PresetId::new(HOME)),
        ..record(ScanState::Started, T0, 1)
    }
}

/// The cameras `fx` sends home, each with its preset.
pub(super) fn sent(fx: &[Effect]) -> Vec<(DeviceId, String)> {
    let sends = fx.iter().filter_map(|e| match e {
        Effect::Sitemap(SitemapEffect::SendHome { device, preset, .. }) => {
            Some((device.clone(), preset.as_str().to_owned()))
        }
        _ => None,
    });
    sends.collect()
}

/// The send-home of `fx` is answered.
pub(super) fn acknowledge(st: &mut AppState, fx: &[Effect]) -> Vec<Effect> {
    let ticket = fx.iter().find_map(|e| match e {
        Effect::Sitemap(SitemapEffect::SendHome { ticket, .. }) => Some(*ticket),
        _ => None,
    });
    let ticket = ticket.expect("a send-home");
    send(st, SitemapMsg::SentHome { ticket }, T0)
}

/// Closes the Map and opens it again.
fn reopen(st: &mut AppState) -> Vec<Effect> {
    send(st, SitemapMsg::MapHidden, T0);
    show(st, T0)
}

/// The next session, with what `st` has on the disk.
pub(super) fn restart(st: &AppState) -> (AppState, Vec<Effect>) {
    let kept = st.sitemap.scans.records().expect("records").clone();
    let mut next = ptz(1);
    show(&mut next, T0);
    let fx = send(&mut next, SitemapMsg::ScansLoaded(kept), T0);
    (next, fx)
}

#[test]
fn a_camera_left_turned_away_goes_home_once() {
    let (mut st, fx) = open(1, &[(0, crashed())]);
    assert_eq!(sent(&fx), [], "the try is not on the disk yet");
    let (on_disk, _) = saved(&fx).expect("a save");
    let written = &on_disk.0[&key(0)];
    assert_eq!(
        (written.state, written.attempts),
        (ScanState::Interrupted, 1)
    );
    assert!(written.home_settled);

    let fx = answer(&mut st, &fx, true);
    assert_eq!(sent(&fx), [(dev(0), HOME.to_owned())]);
    // The preset scheduler hears of the move, so a patrol does not take the camera meanwhile.
    assert!(st.last_own_move(&dev(0)).is_some());

    let fx = acknowledge(&mut st, &fx);
    assert_eq!(sent(&fx), []);
    assert!(!scans(&fx), "the attempt was a moment ago");
    let record = of(&st, 0).expect("a record");
    assert_eq!((record.state, record.attempts), (ScanState::Interrupted, 1));
    // The answer is no proof that the camera arrived, and it changes nothing on the disk.
    assert_eq!((record.parked, record.home_settled), (None, true));
    assert!(saved(&fx).is_none());

    // Still unconfirmed, and still not sent a second time.
    assert!(reopen(&mut st).is_empty());
    let (_, fx) = restart(&st);
    assert!(fx.is_empty(), "{fx:?}");
}

#[test]
fn a_second_crash_does_not_make_it_a_second_try() {
    let (mut st, fx) = open(1, &[(0, crashed())]);
    answer(&mut st, &fx, true);
    let (_, fx) = restart(&st);
    assert!(fx.is_empty(), "{fx:?}");
}

#[test]
fn an_exit_that_never_saw_the_camera_home_counts_too() {
    let left = ScanRecord {
        state: ScanState::Interrupted,
        moves: 4,
        ..crashed()
    };
    let (mut st, fx) = open(1, &[(0, left)]);
    assert_eq!(sent(&answer(&mut st, &fx, true)).len(), 1);
}

#[test]
fn a_camera_that_is_home_or_ended_otherwise_stays() {
    let parked = ScanRecord {
        parked: Some(true),
        ..crashed()
    };
    let ended = |state| ScanRecord { state, ..crashed() };
    let others = [ScanState::Done, ScanState::Failed, ScanState::Declined].map(ended);
    for record in others.into_iter().chain([parked]) {
        let (_, fx) = open(1, &[(0, record.clone())]);
        assert!(fx.is_empty(), "{record:?}: {fx:?}");
    }
}

#[test]
fn nothing_is_sent_while_the_map_is_closed() {
    let mut st = ptz(1);
    let file = records(&[(0, crashed())]);
    assert!(
        send(&mut st, SitemapMsg::Load, T0)
            .iter()
            .all(|e| { matches!(e, Effect::Sitemap(SitemapEffect::Load)) })
    );
    assert!(send(&mut st, SitemapMsg::ScansLoaded(file), T0).is_empty());
    let fx = show(&mut st, T0);
    assert_eq!(sent(&answer(&mut st, &fx, true)).len(), 1);
}

#[test]
fn leaving_the_map_before_the_save_ends_keeps_it_for_later() {
    let (mut st, fx) = open(1, &[(0, crashed())]);
    let left = send(&mut st, SitemapMsg::MapHidden, T0);
    assert!(!saved(&left).expect("a save").0.0[&key(0)].home_settled);
    assert_eq!(sent(&answer(&mut st, &fx, true)), []);
    assert_eq!(sent(&answer(&mut st, &left, true)), []);

    let fx = show(&mut st, T0);
    assert_eq!(sent(&answer(&mut st, &fx, true)).len(), 1);
}

/// A change of the state that makes one start check fail, or undoes that.
type Change = fn(&mut AppState);

/// Each start check with a way to fail it and a way to pass again.
const CHECKS: [(&str, Change, Change); 5] = [
    (
        "known",
        |st| st.cameras.clear(),
        |st| {
            st.cameras = ptz(1).cameras;
        },
    ),
    (
        "eco",
        |st| st.settings.eco = true,
        |st| {
            st.settings.eco = false;
        },
    ),
    (
        "recording",
        |st| {
            st.recordings.insert(dev(0), Instant::now());
        },
        |st| st.recordings.clear(),
    ),
    ("live", |st| st.tiles.clear(), |st| st.tiles = ptz(1).tiles),
    (
        "presets",
        |st| st.presets.clear(),
        |st| {
            st.presets = ptz(1).presets;
        },
    ),
];

#[test]
fn a_failed_start_check_sends_nothing_and_leaves_it_for_the_next_opening() {
    for (what, fail, pass) in CHECKS {
        let mut st = ptz(1);
        fail(&mut st);
        show(&mut st, T0);
        let file = records(&[(0, crashed())]);
        let fx = send(&mut st, SitemapMsg::ScansLoaded(file), T0);
        assert!(fx.is_empty(), "{what}: {fx:?}");

        pass(&mut st);
        let fx = reopen(&mut st);
        let fx = answer(&mut st, &fx, true);
        assert_eq!(sent(&fx).len(), 1, "{what}");
    }
}

#[test]
fn a_start_check_that_fails_during_the_save_leaves_it_for_the_next_opening() {
    let (mut st, fx) = open(1, &[(0, crashed())]);
    st.settings.eco = true;
    let fx = answer(&mut st, &fx, true);
    assert_eq!(sent(&fx), []);
    assert!(!saved(&fx).expect("a save").0.0[&key(0)].home_settled);

    st.settings.eco = false;
    let fx = reopen(&mut st);
    assert_eq!(sent(&answer(&mut st, &fx, true)).len(), 1);
}

#[test]
fn the_answer_of_an_older_save_does_not_send_the_camera() {
    let (mut st, fx) = open(1, &[(0, crashed())]);
    let (_, ticket) = saved(&fx).expect("a save");
    let older = SitemapMsg::ScansSaved {
        ticket: ticket - 1,
        ok: true,
    };
    let early = send(&mut st, older, T0);
    assert_eq!(sent(&early), [], "the try is not on the disk yet");
    assert_eq!(sent(&answer(&mut st, &fx, true)).len(), 1);
}

/// Removes the preset the crashed scan started from.
fn delete_home(st: &mut AppState) {
    let list = st.presets.get_mut(&dev(0)).expect("presets");
    list.retain(|p| p.id.as_str() != HOME);
}

#[test]
fn a_home_that_was_deleted_is_not_recalled() {
    let mut st = ptz(1);
    delete_home(&mut st);
    show(&mut st, T0);
    let file = records(&[(0, crashed())]);
    let fx = send(&mut st, SitemapMsg::ScansLoaded(file), T0);
    assert!(fx.is_empty(), "{fx:?}");

    // Also when it goes while the try is being written.
    let (mut st, fx) = open(1, &[(0, crashed())]);
    delete_home(&mut st);
    let fx = answer(&mut st, &fx, true);
    assert_eq!(sent(&fx), []);
    assert!(!of(&st, 0).expect("a record").home_settled);
}

#[test]
fn an_old_record_without_a_home_goes_to_the_first_preset() {
    let old = br#"{"version":1,"cameras":{"KEY":{"state":"started","at":1800000000,"attempts":2,"moves":0,"parked":null}}}"#;
    let old = String::from_utf8_lossy(old).replace("KEY", &key(0).0);
    let file = ScanRecords::from_bytes(old.as_bytes()).expect("an old file still loads");
    let again = String::from_utf8(file.to_bytes().expect("bytes")).expect("text");
    assert!(!again.contains("\"home\""), "an absent home is left out");
    let mut st = ptz(1);
    show(&mut st, T0);
    let fx = send(&mut st, SitemapMsg::ScansLoaded(file), T0);
    let fx = answer(&mut st, &fx, true);
    assert_eq!(sent(&fx), [(dev(0), "1".to_owned())]);
    assert_eq!(of(&st, 0).expect("a record").attempts, 2);
}

#[test]
fn a_failed_save_moves_nothing_and_the_next_session_tries() {
    let (mut st, fx) = open(2, &[(0, crashed())]);
    let fx = answer(&mut st, &fx, false);
    assert!(fx.is_empty(), "{fx:?}");
    assert!(reopen(&mut st).is_empty());
    assert!(!of(&st, 0).expect("a record").home_settled);
}

#[test]
fn after_the_answer_the_pass_goes_on_without_a_second_try() {
    let (mut st, fx) = open(2, &[(0, crashed())]);
    let fx = answer(&mut st, &fx, true);
    let fx = acknowledge(&mut st, &fx);
    assert_eq!(of(&st, 0).expect("a record").parked, None);
    let fx = answer(&mut st, &fx, true);
    assert_eq!(sent(&fx), []);
    assert!(st.scan.is_scanning(&dev(1)), "{fx:?}");
}

#[test]
fn cameras_that_are_due_wait_for_the_answer() {
    let (mut st, fx) = open(2, &[(0, crashed())]);
    assert!(!st.sitemap.sweep.is_active());
    let fx = answer(&mut st, &fx, true);
    assert!(!st.sitemap.sweep.is_active() && !scans(&fx));
    assert!(
        show(&mut st, T0).is_empty(),
        "the Map tells its cameras again"
    );

    // Nobody else starts a scan meanwhile either.
    st.scan.approved = true;
    let (_, plan) = due_plans(&st, T0).pop().expect("a due camera");
    let start = ScanEvent::Start {
        device: dev(1),
        plan,
        origin: ScanOrigin::Dialog,
    };
    let none = crate::state::scan::reduce_at(&mut st, start, Instant::now());
    assert!(none.is_empty(), "{none:?}");
    assert_eq!(st.scan.rejected, Some(StartError::Busy));

    let fx = acknowledge(&mut st, &fx);
    assert!(st.sitemap.sweep.is_active());
    assert!(scans(&answer(&mut st, &fx, true)));
}

#[test]
fn two_cameras_go_home_one_after_the_other() {
    let (mut st, fx) = open(2, &[(0, crashed()), (1, crashed())]);
    let fx = answer(&mut st, &fx, true);
    assert_eq!(sent(&fx), [(dev(0), HOME.to_owned())]);
    let fx = acknowledge(&mut st, &fx);
    assert_eq!(sent(&fx), []);
    let fx = answer(&mut st, &fx, true);
    assert_eq!(sent(&fx), [(dev(1), HOME.to_owned())]);
}

#[test]
fn only_the_recovery_creates_a_send_home() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    production_sources(&src, &mut files);
    // A pattern ends in `..` or stands before `=>` or `} = effect`; the rest makes the value.
    let makes = |text: &str| {
        let uses = text.split("SitemapEffect::SendHome {").skip(1);
        let made = uses.filter(|rest| {
            let (fields, after) = rest.split_once('}').unwrap_or((rest, ""));
            let after = after.trim_start();
            let pattern = fields.trim_end().ends_with("..")
                || after.starts_with("=>")
                || after.starts_with("= ");
            !pattern
        });
        made.count()
    };
    let made = files
        .iter()
        .map(|(name, text)| (name.as_str(), makes(text)));
    let made: Vec<_> = made.filter(|(_, n)| *n > 0).collect();
    assert_eq!(made, [("recovery.rs", 1)]);
}
