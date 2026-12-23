//! How the map's own pass begins: the records are read first, a `Started` record is on the disk
//! before the first move, and only the open Map starts it.

use super::auto_scan::{T0, ptz, record, records, turning};
use super::sweep::{grabs, scans};
use super::*;
use crate::state::scan::{ScanInput, StartError};

/// Handles `m` at the wall time `unix`.
pub(super) fn send(st: &mut AppState, m: SitemapMsg, unix: u64) -> Vec<Effect> {
    let tick = Instant::now();
    super::super::update::update_at(st, m, Now { tick, unix })
}

/// The Map screen opens and tells what the cameras can do.
pub(super) fn show(st: &mut AppState, unix: u64) -> Vec<Effect> {
    let caps = st.cameras.iter().map(|c| (c.id.clone(), turning()));
    let caps = caps.collect();
    send(st, SitemapMsg::MapShown(caps), unix)
}

/// The records an effect list saves last, with the ticket to answer.
pub(super) fn saved(fx: &[Effect]) -> Option<(ScanRecords, u64)> {
    fx.iter().rev().find_map(|e| match e {
        Effect::Sitemap(SitemapEffect::SaveScans { records, ticket }) => {
            Some((records.clone(), *ticket))
        }
        _ => None,
    })
}

/// The disk answers the last save of `fx`.
pub(super) fn answer(st: &mut AppState, fx: &[Effect], ok: bool) -> Vec<Effect> {
    let (_, ticket) = saved(fx).expect("a save");
    send(st, SitemapMsg::ScansSaved { ticket, ok }, T0)
}

/// Opens the Map of `n` cameras with `of` on the disk; returns what asks for the first save.
pub(super) fn open(n: u8, of: &[(u8, ScanRecord)]) -> (AppState, Vec<Effect>) {
    let mut st = ptz(n);
    show(&mut st, T0);
    let fx = send(&mut st, SitemapMsg::ScansLoaded(records(of)), T0);
    (st, fx)
}

/// The record of camera `n` in the app state.
pub(super) fn of(st: &AppState, n: u8) -> Option<ScanRecord> {
    st.sitemap.scans.records()?.0.get(&key(n)).cloned()
}

#[test]
fn the_first_map_opening_reads_the_records_once() {
    let mut st = ptz(1);
    let fx = show(&mut st, T0);
    assert!(
        matches!(fx[..], [Effect::Sitemap(SitemapEffect::LoadScans)]),
        "{fx:?}"
    );
    assert!(show(&mut st, T0).is_empty(), "it is being read");
}

#[test]
fn no_scan_starts_before_its_record_is_on_the_disk() {
    let (mut st, fx) = open(2, &[]);
    assert!(!scans(&fx), "{fx:?}");
    assert_eq!(grabs(&fx), 0);
    assert!(st.sitemap.sweep.is_active());
    let (on_disk, _) = saved(&fx).expect("a save");
    let want = ScanRecord {
        state: ScanState::Started,
        at: T0,
        attempts: 1,
        moves: 0,
        parked: None,
        home: Some(camdeck_core::ids::PresetId::new("1")),
        home_settled: false,
    };
    assert_eq!(on_disk, records(&[(0, want)]));
    assert!(!st.scan.is_scanning(&dev(0)));

    let fx = answer(&mut st, &fx, true);
    assert!(scans(&fx), "{fx:?}");
    assert!(st.scan.is_scanning(&dev(0)));
}

#[test]
fn a_new_attempt_counts_on() {
    let old = record(ScanState::Failed, T0 - 80_000, 2);
    let (st, _) = open(1, &[(0, old)]);
    assert_eq!(of(&st, 0).map(|r| r.attempts), Some(3));
}

#[test]
fn a_failed_write_starts_no_scan_for_the_rest_of_the_session() {
    let (mut st, fx) = open(2, &[]);
    let fx = answer(&mut st, &fx, false);
    assert!(!scans(&fx), "{fx:?}");
    assert_eq!(of(&st, 0), None);
    assert!(!st.sitemap.sweep.is_active());
    st.sitemap.build = Default::default();
    send(&mut st, SitemapMsg::MapHidden, T0);
    assert!(show(&mut st, T0 + 900_000).is_empty());
}

#[test]
fn an_unreadable_file_starts_nothing_and_is_never_written() {
    let mut st = ptz(1);
    show(&mut st, T0);
    assert!(send(&mut st, SitemapMsg::ScansUnreadable, T0).is_empty());
    send(&mut st, SitemapMsg::MapHidden, T0);
    assert!(show(&mut st, T0).is_empty());
    // Even a scan the owner starts does not write over it.
    let rep = super::sweep::report(0, 4, 0, false);
    let fx = super::sweep::finish(&mut st, &rep);
    assert!(fx.is_empty(), "{fx:?}");
}

#[test]
fn a_map_with_nothing_due_does_nothing_and_leaves_no_note() {
    let (mut st, fx) = open(1, &[(0, record(ScanState::Done, T0, 1))]);
    assert!(fx.is_empty(), "{fx:?}");
    assert!(show(&mut st, T0).is_empty());
    assert_eq!(st.sitemap.sweep.note(), None);
    assert!(!st.sitemap.build.is_busy());
}

#[test]
fn a_read_only_map_or_a_running_build_starts_no_pass() {
    let mut st = ptz(1);
    send(&mut st, SitemapMsg::ScansLoaded(records(&[])), T0);
    st.sitemap.read_only = true;
    assert!(show(&mut st, T0).is_empty());
    st.sitemap.read_only = false;
    send(&mut st, SitemapMsg::StartBuild, T0);
    assert!(show(&mut st, T0).is_empty());
}

#[test]
fn showing_the_map_again_changes_nothing() {
    let (mut st, fx) = open(2, &[]);
    assert!(show(&mut st, T0).is_empty());
    answer(&mut st, &fx, true);
    assert!(show(&mut st, T0).is_empty());
    assert_eq!(st.sitemap.sweep.position(), Some((1, 2)));
}

#[test]
fn records_that_arrive_after_the_map_closed_start_nothing() {
    let mut st = ptz(1);
    show(&mut st, T0);
    send(&mut st, SitemapMsg::MapHidden, T0);
    let fx = send(&mut st, SitemapMsg::ScansLoaded(records(&[])), T0);
    assert!(fx.is_empty(), "{fx:?}");
}

#[test]
fn cancel_or_leaving_while_the_save_is_pending_starts_no_scan() {
    let old = record(ScanState::Failed, T0 - 80_000, 1);
    for m in [SitemapMsg::CancelBuild, SitemapMsg::MapHidden] {
        for before in [None, Some(old.clone())] {
            let list: Vec<_> = before.iter().map(|r| (0, r.clone())).collect();
            let (mut st, fx) = open(2, &list);
            let left = send(&mut st, m.clone(), T0);
            assert_eq!(of(&st, 0), before, "the record is put back");
            assert_eq!(saved(&left).expect("a save").0, records(&list));
            assert_eq!(grabs(&left), 2, "the stills build runs");
            assert!(!st.sitemap.sweep.is_active());
            let late = answer(&mut st, &fx, true);
            assert!(!scans(&late), "{late:?}");
        }
    }
}

#[test]
fn the_retry_and_a_plain_build_move_no_camera() {
    for m in [SitemapMsg::DaylightDue(1), SitemapMsg::StartBuild] {
        let mut st = ptz(1);
        run(&mut st, SitemapMsg::RetryInDaylight);
        send(&mut st, SitemapMsg::ScansLoaded(records(&[])), T0);
        assert_eq!(due_plans(&st, T0).len(), 1);
        let fx = send(&mut st, m, T0);
        assert_eq!(grabs(&fx), 1);
        assert!(!scans(&fx) && saved(&fx).is_none(), "{fx:?}");
        assert!(!st.sitemap.sweep.is_active());
    }
}

#[test]
fn a_refusal_puts_the_old_record_back() {
    let old = record(ScanState::Failed, T0 - 80_000, 1);
    let (mut st, fx) = open(1, &[(0, old.clone())]);
    st.settings.eco = true;
    let fx = answer(&mut st, &fx, true);
    assert_eq!(of(&st, 0), Some(old.clone()));
    assert_eq!(saved(&fx).expect("a save").0, records(&[(0, old)]));
    assert_eq!(grabs(&fx), 1);
    assert_eq!(
        st.sitemap.sweep.note(),
        Some(crate::sitemap::sweep::Fallback::Refused(StartError::Eco))
    );
}

#[test]
fn a_refusal_leaves_the_scan_dialogs_message_alone() {
    let (mut st, fx) = open(1, &[]);
    st.settings.eco = true;
    st.scan.rejected = Some(StartError::BudgetExhausted);
    answer(&mut st, &fx, true);
    assert_eq!(st.scan.rejected, Some(StartError::BudgetExhausted));
}

/// Every production source file of the crate, without test folders and test files.
pub(super) fn production_sources(dir: &std::path::Path, out: &mut Vec<(String, String)>) {
    for entry in std::fs::read_dir(dir).expect("a folder") {
        let path = entry.expect("an entry").path();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if name.starts_with("tests") {
            continue;
        }
        if path.is_dir() {
            production_sources(&path, out);
        } else if name.ends_with(".rs") {
            let text = std::fs::read_to_string(&path).expect("a source file");
            out.push((name.into_owned(), text));
        }
    }
}

#[test]
fn only_the_open_map_starts_the_automatic_pass() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    production_sources(&src, &mut files);
    files.sort();
    let uses = |what: &str| -> Vec<(&str, usize)> {
        let hits = files
            .iter()
            .map(|(name, text)| (name.as_str(), text.matches(what).count()));
        hits.filter(|(_, n)| *n > 0).collect()
    };
    // The pass is begun in one place, behind the check that the Map is open.
    assert_eq!(uses("begin_due("), [("auto_scan.rs", 1), ("sweep.rs", 1)]);
    // And only the message of the Map screen opens it.
    assert_eq!(uses("auto_scan::shown("), [("update.rs", 1)]);
    let update = files.iter().find(|(_, t)| t.contains("auto_scan::shown("));
    let (_, text) = update.expect("the message handler");
    assert!(text.contains("SitemapMsg::MapShown(caps) => auto_scan::shown("));
}

/// Ends the scan through the reducer, as the runner would.
pub(super) fn abort(st: &mut AppState, why: crate::state::scan::AbortReason) -> Vec<Effect> {
    let now = Instant::now();
    let mut fx = super::sweep::runner(st, ScanInput::Abort(why), now);
    fx.extend(super::sweep::wind_down(st));
    fx
}
