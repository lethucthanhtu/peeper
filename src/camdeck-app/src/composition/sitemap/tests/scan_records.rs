//! The scan records on the disk: read, written, and left alone when they cannot be read.

use super::*;
use crate::composition::sitemap::scan_records::{FsScanRecordStore, ScanRecordStore};
use crate::sitemap::{ScanRecord, ScanRecords, ScanState};

/// A store with no file, for the runners of the other tests.
pub(super) struct NoRecords;

impl ScanRecordStore for NoRecords {
    fn load(&self) -> Result<Option<ScanRecords>, StoreError> {
        Ok(None)
    }
    fn save(&self, _: &ScanRecords) -> Result<(), StoreError> {
        Ok(())
    }
}

fn some(state: ScanState) -> ScanRecords {
    let rec = ScanRecord {
        state,
        at: 7,
        attempts: 1,
        moves: 2,
        parked: None,
        home: None,
        home_settled: false,
    };
    ScanRecords([(CameraKey("cam".into()), rec)].into())
}

fn on_disk(root: &std::path::Path) -> Runner {
    let (mut r, _) = runner(FakeSource::default(), FakeSite::default());
    r.scans = Arc::new(FsScanRecordStore::new(root));
    r
}

#[test]
fn records_come_back_as_they_were_saved() {
    let dir = tempfile::tempdir().expect("a folder");
    let r = on_disk(dir.path());
    assert!(
        matches!(r.load_scans(), SitemapMsg::ScansLoaded(s) if s == ScanRecords::default()),
        "no file yet"
    );
    let saved = r.save_scans(&some(ScanState::Started), 4);
    assert!(matches!(
        saved,
        SitemapMsg::ScansSaved {
            ticket: 4,
            ok: true
        }
    ));
    assert!(dir.path().join("sitemap").join("scans.json").is_file());
    assert!(matches!(r.load_scans(), SitemapMsg::ScansLoaded(s) if s == some(ScanState::Started)));
}

#[test]
fn an_unreadable_records_file_is_reported_and_kept() {
    let dir = tempfile::tempdir().expect("a folder");
    let path = dir.path().join("sitemap").join("scans.json");
    std::fs::create_dir_all(path.parent().expect("a parent")).expect("a folder");
    for text in ["not json", r#"{"version":99}"#] {
        std::fs::write(&path, text).expect("a file");
        let r = on_disk(dir.path());
        assert!(matches!(r.load_scans(), SitemapMsg::ScansUnreadable));
        assert_eq!(std::fs::read_to_string(&path).expect("the file"), text);
    }
}

#[test]
fn a_failed_write_is_answered_as_failed() {
    let dir = tempfile::tempdir().expect("a folder");
    // A file stands where the folder should be.
    std::fs::write(dir.path().join("sitemap"), "x").expect("a file");
    let r = on_disk(dir.path());
    assert!(matches!(
        r.save_scans(&some(ScanState::Started), 1),
        SitemapMsg::ScansSaved {
            ticket: 1,
            ok: false
        }
    ));
}

#[test]
fn an_older_save_never_replaces_a_newer_one() {
    let dir = tempfile::tempdir().expect("a folder");
    let mut r = on_disk(dir.path());
    r.scan_ticket = 2;
    r.save_scans(&some(ScanState::Done), 2);
    r.scan_ticket = 1;
    let late = r.save_scans(&some(ScanState::Started), 1);
    assert!(matches!(late, SitemapMsg::ScansSaved { ok: true, .. }));
    assert!(matches!(r.load_scans(), SitemapMsg::ScansLoaded(s) if s == some(ScanState::Done)));
}
