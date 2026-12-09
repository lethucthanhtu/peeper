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

use camdeck_sync::RecordKind;
use camdeck_sync::records::SyncState;
use camdeck_sync::records::merge::{Change, LocalItem};
use camdeck_sync::records::state::digest;
use serde::{Deserialize, Serialize};

/// What one change leaves in the config.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Expect {
    kind: RecordKind,
    local_id: String,
    /// Digest of the payload the item must have; `None` when the item must be gone.
    digest: Option<String>,
}

/// The state a round reached by merging, and the changes it handed to the app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApplyMarker {
    merged: SyncState,
    expect: Vec<Expect>,
}

impl ApplyMarker {
    /// The marker for `merged`, reached by a merge that planned `changes`.
    pub fn new(merged: &SyncState, changes: &[Change]) -> ApplyMarker {
        let expect = changes
            .iter()
            .map(|c| match c {
                Change::Upsert {
                    kind,
                    local_id,
                    payload,
                } => Expect {
                    kind: *kind,
                    local_id: local_id.clone(),
                    digest: Some(digest(payload)),
                },
                Change::Delete { kind, local_id } => Expect {
                    kind: *kind,
                    local_id: local_id.clone(),
                    digest: None,
                },
            })
            .collect();
        ApplyMarker {
            merged: merged.clone(),
            expect,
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
