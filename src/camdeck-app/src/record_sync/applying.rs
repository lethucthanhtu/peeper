//! The marker that covers the gap between applying pulled changes and the first state save.
//!
//! A round saves its state only after the app applied the pulled changes (see `round`). If the
//! app stops in that gap, the file still describes the world before the pull while the config
//! already holds the pulled data, and the next round would read the difference as a local edit,
//! stamp it with a fresh clock and push it over whatever another PC wrote since.
//!
//! So [`start`](super::round::start) saves a marker next to the old state before it hands out the
//! changes: the state the merge reached, and what each changed item must look like once applied.
//! The next round resolves it against the live config. It carries on from the merged state only
//! when every change is visibly in the config; in any other case (not applied, applied and then
//! edited) it falls back to the old state, which is the plain last-writer-wins path.

use camdeck_config::model::Config;
use camdeck_sync::RecordKind;
use camdeck_sync::records::SyncState;
use camdeck_sync::records::merge::{Change, LocalItem};
use camdeck_sync::records::state::digest;
use serde::{Deserialize, Serialize};

use super::mapper::{apply, items};

/// What one change leaves in the config.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Expect {
    pub kind: RecordKind,
    pub local_id: String,
    /// Digest of the payload the item must have; `None` when the item must be gone.
    pub digest: Option<String>,
}

/// What each of `changes` leaves in `cfg` once applied, found by applying them to a copy. The
/// config can normalize what it takes, so this is read off the result and not off the payloads.
pub fn expected(cfg: &Config, changes: &[Change]) -> Vec<Expect> {
    let mut applied = cfg.clone();
    apply(&mut applied, changes);
    let after = items(&applied);
    changes
        .iter()
        .map(|c| {
            let (kind, local_id) = match c {
                Change::Upsert { kind, local_id, .. } | Change::Delete { kind, local_id } => {
                    (*kind, local_id.clone())
                }
            };
            let digest = after
                .iter()
                .find(|i| i.kind == kind && i.local_id == local_id)
                .map(|i| digest(&i.payload));
            Expect {
                kind,
                local_id,
                digest,
            }
        })
        .collect()
}

/// The state a round reached by merging, and the changes it handed to the app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApplyMarker {
    merged: SyncState,
    expect: Vec<Expect>,
}

impl ApplyMarker {
    /// The marker for `merged`, reached by a merge whose changes should leave `expect`.
    pub fn new(merged: &SyncState, expect: &[Expect]) -> ApplyMarker {
        ApplyMarker {
            merged: merged.clone(),
            expect: expect.to_vec(),
        }
    }

    /// The state to carry on from: the merged one when `items` show every change applied,
    /// otherwise `committed`, the state saved before the pull.
    pub fn resolve(self, committed: SyncState, items: &[LocalItem]) -> SyncState {
        if self.expect.iter().all(|e| e.holds(items)) {
            self.merged
        } else {
            committed
        }
    }
}

impl Expect {
    fn holds(&self, items: &[LocalItem]) -> bool {
        let now = items
            .iter()
            .find(|i| i.kind == self.kind && i.local_id == self.local_id);
        match (&self.digest, now) {
            (Some(want), Some(item)) => digest(&item.payload) == *want,
            (None, None) => true,
            _ => false,
        }
    }
}
