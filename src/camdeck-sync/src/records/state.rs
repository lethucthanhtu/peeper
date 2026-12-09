//! What one device remembers about the account's records between rounds (ADR-0063).
//!
//! The app stores this per user id in `<DataDir>/sync-state.toml`. It holds no secret and no
//! payload: only ids, clock stamps and payload digests.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::RecordKind;

use super::hlc::{Hlc, HlcClock, HlcError};

/// Version of the state layout. A file with another version is started fresh, which is safe:
/// with no state, deletes are never inferred.
pub const STATE_VERSION: u32 = 1;

/// One record this device knows about.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// Record kind.
    pub kind: RecordKind,
    /// Local item the record maps to (a `DeviceId`, or `prefs`). `None` for tombstones and for
    /// records this device does not hold.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_id: Option<String>,
    /// Clock stamp of the version this device holds.
    pub hlc: String,
    /// The version is a tombstone.
    #[serde(default)]
    pub deleted: bool,
    /// SHA-256 (hex) of the local payload last synced. `None` means "take the current local
    /// payload as synced without stamping it", set after a remote change was applied.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub digest: Option<String>,
    /// The version is not on the server yet.
    #[serde(default)]
    pub dirty: bool,
}

impl Entry {
    /// The entry maps a live local item.
    pub fn live_local(&self) -> Option<&str> {
        if self.deleted {
            None
        } else {
            self.local_id.as_deref()
        }
    }
}

/// Per-account sync state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncState {
    /// Layout version, [`STATE_VERSION`].
    pub version: u32,
    /// Random uuid this device writes clock stamps under. It is not the directory device id, so
    /// records do not name the device that wrote them.
    pub writer: String,
    /// Highest clock stamp made or seen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clock: Option<String>,
    /// Highest clock stamp pulled, the incremental pull cursor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
    /// Unix ms of the last full reconcile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_full_ms: Option<u64>,
    /// Records by record id.
    #[serde(default)]
    pub records: BTreeMap<String, Entry>,
    /// Records that could not be opened on this device yet; fetched again on every full
    /// reconcile. Never a reason to delete anything.
    #[serde(default)]
    pub unreadable: BTreeSet<String>,
}

impl SyncState {
    /// A fresh state writing under `writer` (a lowercase uuid).
    pub fn new(writer: String) -> SyncState {
        SyncState {
            version: STATE_VERSION,
            writer,
            clock: None,
            cursor: None,
            last_full_ms: None,
            records: BTreeMap::new(),
            unreadable: BTreeSet::new(),
        }
    }

    /// The clock, resumed after the stored stamp. A corrupt stored stamp is dropped: the clock
    /// then restarts at the wall clock and is raised again by every stamp it observes.
    pub fn clock(&self) -> Result<HlcClock, HlcError> {
        let last = self.clock.as_deref().and_then(|c| Hlc::parse(c).ok());
        HlcClock::new(&self.writer, last)
    }

    /// Store the clock's position.
    pub fn save_clock(&mut self, clock: &HlcClock) {
        self.clock = clock.last().map(Hlc::to_string);
    }

    /// Record id of the live entry for a local item, if any.
    pub fn record_for(&self, kind: RecordKind, local_id: &str) -> Option<&str> {
        self.records
            .iter()
            .find(|(_, e)| e.kind == kind && e.live_local() == Some(local_id))
            .map(|(id, _)| id.as_str())
    }

    /// Number of versions not on the server yet.
    pub fn pending(&self) -> usize {
        self.records.values().filter(|e| e.dirty).count()
    }
}

/// SHA-256 of a payload, lowercase hex.
pub fn digest(payload: &[u8]) -> String {
    let hash = Sha256::digest(payload);
    let mut out = String::with_capacity(64);
    for b in hash {
        out.push(char::from(HEX[usize::from(b >> 4)]));
        out.push(char::from(HEX[usize::from(b & 15)]));
    }
    out
}

const HEX: &[u8; 16] = b"0123456789abcdef";

#[cfg(test)]
mod tests {
    use super::*;

    const W: &str = "00000000-0000-4000-8000-000000000001";

    #[test]
    fn digest_is_hex_sha256() {
        assert_eq!(
            digest(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn clock_resumes_after_the_stored_stamp() {
        let mut state = SyncState::new(W.to_owned());
        let mut clock = state.clock().expect("clock");
        let first = clock.stamp(5_000);
        state.save_clock(&clock);
        let mut again = state.clock().expect("clock");
        assert!(again.stamp(1_000) > first);
    }

    #[test]
    fn a_corrupt_clock_restarts_at_the_wall_clock() {
        let mut state = SyncState::new(W.to_owned());
        state.clock = Some("garbage".to_owned());
        let mut clock = state.clock().expect("clock");
        assert_eq!(clock.stamp(7).ms(), 7);
    }

    #[test]
    fn record_for_finds_only_live_entries() {
        let mut state = SyncState::new(W.to_owned());
        let entry = |deleted| Entry {
            kind: RecordKind::Camera,
            local_id: Some("cam".to_owned()),
            hlc: String::new(),
            deleted,
            digest: None,
            dirty: false,
        };
        state.records.insert("a".to_owned(), entry(true));
        assert_eq!(state.record_for(RecordKind::Camera, "cam"), None);
        state.records.insert("b".to_owned(), entry(false));
        assert_eq!(state.record_for(RecordKind::Camera, "cam"), Some("b"));
        assert_eq!(state.record_for(RecordKind::Prefs, "cam"), None);
    }
}
