//! What the map remembers about the panorama scans of each PTZ camera (ADR-0078 section 4).
//!
//! The records decide whether a camera may scan by itself again, so they are written before the
//! first move and again at the end. They hold no camera name, address or credential: the key is
//! the camera key the site file already uses, and the home position is the preset's own id.
//!
//! [`ScanRecords`] is the file, [`ScanBook`] the copy in the app state together with what is
//! known about the file. While the file could not be read or written, no camera moves by itself.

use std::collections::BTreeMap;

use camdeck_core::ids::PresetId;
use camdeck_sitemap::CameraKey;
use camdeck_sitemap::model::FileError;
use serde::{Deserialize, Serialize};

use super::SitemapEffect;
use crate::state::scan::ScanReport;

/// The version of `scans.json` this build writes.
const VERSION: u32 = 1;

/// How the last scan of a camera went.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScanState {
    /// Written before the first move. With no scan running, a crash left it behind.
    Started,
    /// The scan went through; the camera is not scanned by itself again.
    Done,
    /// A technical failure; the camera may be tried again later.
    Failed,
    /// The owner stopped the scan or took the camera over; it is not scanned by itself again.
    Declined,
    /// The app closed during the scan; counts as a failed attempt.
    Interrupted,
}

/// The last scan of one camera.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScanRecord {
    /// How it went.
    pub state: ScanState,
    /// When the record was written, UTC seconds since 1970.
    pub at: u64,
    /// How many scans of this camera were tried so far, this one included.
    pub attempts: u32,
    /// How many moves the scan sent, the way home included. A scan that a crash cut off counts at
    /// least one: nobody knows how many it sent.
    pub moves: u32,
    /// Whether the camera is back home after the scan: `Some(true)` only when a picture showed
    /// it there, `Some(false)` when the way home failed or a picture showed another view. `None`
    /// when nobody knows; the camera may still have answered the command (see
    /// [`Self::home_settled`]).
    pub parked: Option<bool>,
    /// The preset the scan goes home to; `None` in a file from before this was written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home: Option<PresetId>,
    /// Nothing more is done about the way home: the camera answered the command to go there, a
    /// send-home was tried, a manual command came first, or the scan never moved it.
    #[serde(default)]
    pub home_settled: bool,
}

impl ScanRecord {
    /// Whether the app closed during the scan and may have left the camera turned away.
    pub(super) fn needs_home(&self) -> bool {
        self.state == ScanState::Interrupted && self.parked != Some(true) && !self.home_settled
    }
}

/// The last scan of every camera that has one: the content of `scans.json`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScanRecords(pub BTreeMap<CameraKey, ScanRecord>);

/// The file as written.
#[derive(Serialize, Deserialize)]
struct Document {
    version: u32,
    cameras: BTreeMap<CameraKey, ScanRecord>,
}

/// The part of the file every version has.
#[derive(Deserialize)]
struct Head {
    version: Option<u32>,
}

impl ScanRecords {
    /// The bytes of `scans.json`.
    pub fn to_bytes(&self) -> Result<Vec<u8>, FileError> {
        let doc = Document {
            version: VERSION,
            cameras: self.0.clone(),
        };
        serde_json::to_vec_pretty(&doc).map_err(|e| FileError::Encode(e.to_string()))
    }

    /// Reads `scans.json`. A file of another version is an error, never a guess: the records
    /// decide whether a camera moves.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, FileError> {
        let malformed = |e: serde_json::Error| FileError::Malformed(e.to_string());
        let head: Head = serde_json::from_slice(bytes).map_err(malformed)?;
        match head.version {
            None => Err(FileError::MissingVersion),
            Some(VERSION) => {
                let doc: Document = serde_json::from_slice(bytes).map_err(malformed)?;
                Ok(Self(doc.cameras))
            }
            Some(found) if found > VERSION => Err(FileError::TooNew { found }),
            Some(older) => Err(FileError::UnsupportedVersion(older.into())),
        }
    }
}

/// What is known about the file behind a [`ScanBook`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Stage {
    /// Nobody asked for it yet.
    #[default]
    NotLoaded,
    /// It is being read.
    Loading,
    /// It was read (or there is none yet).
    Open,
    /// It could not be read. It stays as it is: nothing is written over it.
    Unreadable,
}

/// The records in the app state.
#[derive(Clone, Debug, Default)]
pub struct ScanBook {
    stage: Stage,
    records: ScanRecords,
    /// A write failed, so a new record may not survive this session.
    write_failed: bool,
    /// The ticket of the newest save.
    ticket: u64,
    /// Where the scans about to start go home to, until their records hold it.
    homes: BTreeMap<CameraKey, PresetId>,
}

impl ScanBook {
    /// The records, once they were read.
    pub fn records(&self) -> Option<&ScanRecords> {
        (self.stage == Stage::Open).then_some(&self.records)
    }

    /// The records while a camera may move by itself: they were read and every write went
    /// through.
    pub(super) fn trusted(&self) -> Option<&ScanRecords> {
        self.records().filter(|_| !self.write_failed)
    }

    /// The record of `cam`, as far as it is known.
    pub(super) fn get(&self, cam: &CameraKey) -> Option<ScanRecord> {
        self.records.0.get(cam).cloned()
    }

    /// The ticket of the newest save; its answer means that every record until now is on the
    /// disk.
    pub(super) fn ticket(&self) -> u64 {
        self.ticket
    }

    /// Asks for the file, once in a session.
    pub(super) fn request(&mut self) -> Option<SitemapEffect> {
        if self.stage != Stage::NotLoaded {
            return None;
        }
        self.stage = Stage::Loading;
        Some(SitemapEffect::LoadScans)
    }

    /// The file was read. A record made meanwhile is newer than the one in the file, so it
    /// stays and is written.
    ///
    /// A scan the file calls started was cut off by a crash. It becomes interrupted; its attempt
    /// was counted when it started.
    pub(super) fn loaded(&mut self, mut file: ScanRecords) -> Option<SitemapEffect> {
        if !matches!(self.stage, Stage::NotLoaded | Stage::Loading) {
            return None;
        }
        self.stage = Stage::Open;
        for record in file.0.values_mut() {
            if record.state == ScanState::Started {
                record.state = ScanState::Interrupted;
                record.moves = record.moves.max(1);
            }
        }
        let newer = std::mem::replace(&mut self.records, file);
        if newer.0.is_empty() {
            return None;
        }
        self.records.0.extend(newer.0);
        Some(self.save())
    }

    /// The file could not be read.
    pub(super) fn unreadable(&mut self) {
        self.stage = Stage::Unreadable;
    }

    /// A write failed.
    pub(super) fn write_failed(&mut self) {
        self.write_failed = true;
    }

    /// Whether any camera may still be turned away after a crash.
    pub(super) fn any_needs_home(&self) -> bool {
        self.records.0.values().any(ScanRecord::needs_home)
    }

    /// The scans about to run go home to these presets.
    pub(super) fn plan_homes(&mut self, homes: BTreeMap<CameraKey, PresetId>) {
        self.homes = homes;
    }

    /// A scan of `cam` is about to start: writes that, as one more attempt.
    pub(super) fn started(&mut self, cam: CameraKey, at: u64) -> Option<SitemapEffect> {
        let record = ScanRecord {
            state: ScanState::Started,
            at,
            attempts: self.next_attempt(&cam),
            moves: 0,
            parked: None,
            home: self.homes.remove(&cam),
            home_settled: false,
        };
        self.set(cam, Some(record))
    }

    /// A scan of `cam` ended as `went`. A `Started` record counted this attempt already.
    pub(super) fn ended(
        &mut self,
        cam: CameraKey,
        report: &ScanReport,
        went: ScanState,
        at: u64,
    ) -> Option<SitemapEffect> {
        let (attempts, home) = match self.get(&cam) {
            Some(last) if last.state == ScanState::Started => (last.attempts, last.home),
            _ => (self.next_attempt(&cam), self.homes.remove(&cam)),
        };
        let record = ScanRecord {
            state: went,
            at,
            attempts,
            moves: report.moves,
            parked: report.parked,
            home,
            home_settled: report.moves == 0 || report.home_answered,
        };
        self.set(cam, Some(record))
    }

    /// The number of the attempt after the last one of `cam`, counting from 1.
    fn next_attempt(&self, cam: &CameraKey) -> u32 {
        self.get(cam).map_or(0, |r| r.attempts).saturating_add(1)
    }

    /// Replaces the record of `cam` (`None` removes it). Returns the save, or the read that has
    /// to come first; nothing when the file is unreadable.
    pub(super) fn set(
        &mut self,
        cam: CameraKey,
        record: Option<ScanRecord>,
    ) -> Option<SitemapEffect> {
        match record {
            Some(record) => self.records.0.insert(cam, record),
            None => self.records.0.remove(&cam),
        };
        match self.stage {
            Stage::Open => Some(self.save()),
            Stage::NotLoaded => self.request(),
            Stage::Loading | Stage::Unreadable => None,
        }
    }

    fn save(&mut self) -> SitemapEffect {
        self.ticket += 1;
        SitemapEffect::SaveScans {
            records: self.records.clone(),
            ticket: self.ticket,
        }
    }
}
