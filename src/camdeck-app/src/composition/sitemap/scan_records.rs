//! Reads and writes the scan records of the map, `<DataDir>/sitemap/scans.json`.
//!
//! The records decide whether a camera may move by itself, so the answer always says whether the
//! file could be read or written.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use super::store::{DIR, StoreError, replace};
use super::{Runner, Saves};
use crate::sitemap::{ScanRecords, SitemapMsg};

/// Name of the records file.
const SCANS_FILE: &str = "scans.json";

/// Reads and writes the scan records.
pub trait ScanRecordStore: Send + Sync {
    /// The saved records, or `None` when there is no file yet.
    fn load(&self) -> Result<Option<ScanRecords>, StoreError>;
    /// Replaces the saved records. Either the old or the new file is on disk afterwards.
    fn save(&self, records: &ScanRecords) -> Result<(), StoreError>;
}

/// The records at `<DataDir>/sitemap/scans.json`.
pub struct FsScanRecordStore {
    path: PathBuf,
}

impl FsScanRecordStore {
    /// A store for the records under `data_root`.
    pub fn new(data_root: &Path) -> Self {
        Self {
            path: data_root.join(DIR).join(SCANS_FILE),
        }
    }
}

impl ScanRecordStore for FsScanRecordStore {
    fn load(&self) -> Result<Option<ScanRecords>, StoreError> {
        match std::fs::read(&self.path) {
            Ok(bytes) => Ok(Some(ScanRecords::from_bytes(&bytes)?)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    fn save(&self, records: &ScanRecords) -> Result<(), StoreError> {
        replace(&self.path, &records.to_bytes()?)
    }
}

/// The one order of the record saves of the process, apart from the order of the map's saves.
pub(super) fn shared_saves() -> Arc<Saves> {
    static SAVES: OnceLock<Arc<Saves>> = OnceLock::new();
    SAVES.get_or_init(Arc::default).clone()
}

impl Runner {
    /// Reads the records. A file that cannot be read is logged and stays as it is.
    pub(super) fn load_scans(&self) -> SitemapMsg {
        match self.scans.load() {
            Ok(records) => SitemapMsg::ScansLoaded(records.unwrap_or_default()),
            Err(e) => {
                tracing::warn!(error = %e, "site map: scan records unreadable");
                SitemapMsg::ScansUnreadable
            }
        }
    }

    /// Writes the records unless newer ones are on the disk already, which hold everything these
    /// do, so the answer is the same.
    pub(super) fn save_scans(&self, records: &ScanRecords, ticket: u64) -> SitemapMsg {
        let save = || self.scans.save(records);
        let result = self.scan_saves.in_order(self.scan_ticket, save);
        if let Err(e) = &result {
            tracing::warn!(error = %e, "site map: scan records not saved");
        }
        SitemapMsg::ScansSaved {
            ticket,
            ok: result.is_ok(),
        }
    }
}
