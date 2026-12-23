//! The scan records: what a scan from the dialog changes, and the file.

use super::auto_scan::{T0, ptz, record, records};
use super::auto_scan_start::{answer, of, open, saved, send, show};
use super::*;
use crate::state::scan::ScanReport;

#[test]
fn a_dialog_scan_that_ends_while_the_save_is_pending_is_not_repeated() {
    let (mut st, fx) = open(2, &[]);
    let next = super::sweep::finish(&mut st, &super::sweep::report(0, 4, 0, false));
    assert_eq!(of(&st, 0).map(|r| r.state), Some(ScanState::Done));
    answer(&mut st, &fx, true);
    assert!(!st.scan.is_scanning(&dev(0)));
    answer(&mut st, &next, true);
    assert!(st.scan.is_scanning(&dev(1)));
}

#[test]
fn a_dialog_scan_done_before_the_records_were_read_is_kept() {
    let mut st = ptz(3);
    let fx = super::sweep::finish(&mut st, &super::sweep::report(0, 4, 0, false));
    assert!(
        matches!(fx[..], [Effect::Sitemap(SitemapEffect::LoadScans)]),
        "{fx:?}"
    );
    let disk = records(&[
        (0, record(ScanState::Failed, 5, 1)),
        (1, record(ScanState::Declined, 5, 1)),
    ]);
    let fx = send(&mut st, SitemapMsg::ScansLoaded(disk), T0);
    let (now, _) = saved(&fx).expect("a save");
    assert_eq!(now.0[&key(0)].state, ScanState::Done);
    assert_eq!(now.0[&key(1)].state, ScanState::Declined);
    assert!(!st.sitemap.sweep.is_active(), "the Map is not open");
}

#[test]
fn a_dialog_scan_that_fails_or_is_stopped_changes_no_record() {
    use camdeck_pano::manifest::Outcome;
    for outcome in [Outcome::Failed, Outcome::Aborted] {
        let mut st = ptz(1);
        send(&mut st, SitemapMsg::ScansLoaded(records(&[])), T0);
        let rep = ScanReport {
            outcome,
            ..super::sweep::report(0, 4, 0, false)
        };
        assert!(super::sweep::finish(&mut st, &rep).is_empty());
        assert_eq!(of(&st, 0), None);
    }
}

#[test]
fn records_survive_a_restart_so_no_scan_repeats() {
    let (mut st, fx) = open(1, &[]);
    answer(&mut st, &fx, true);
    let fx = super::sweep::finish(&mut st, &super::sweep::report(0, 4, 0, false));
    let bytes = saved(&fx).expect("a save").0.to_bytes().expect("bytes");
    let back = ScanRecords::from_bytes(&bytes).expect("records");

    let mut st = ptz(1);
    show(&mut st, T0 + 900_000);
    let fx = send(&mut st, SitemapMsg::ScansLoaded(back), T0 + 900_000);
    assert!(fx.is_empty(), "{fx:?}");
}

#[test]
fn a_records_file_of_another_version_is_an_error() {
    use camdeck_sitemap::model::FileError;
    let read = |s: &str| ScanRecords::from_bytes(s.as_bytes());
    assert!(matches!(read("{"), Err(FileError::Malformed(_))));
    assert_eq!(read(r#"{"cameras":{}}"#), Err(FileError::MissingVersion));
    assert_eq!(
        read(r#"{"version":0,"cameras":{}}"#),
        Err(FileError::UnsupportedVersion(0))
    );
    assert_eq!(
        read(r#"{"version":2,"new":[]}"#),
        Err(FileError::TooNew { found: 2 })
    );
}
