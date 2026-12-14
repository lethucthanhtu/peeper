//! The marker that covers the gap between applying pulled changes and the first state save.
//!
//! A round saves its state only after the app applied the pulled changes (see `round`). If the
//! app stops in that gap, the file still describes the world before the pull while the config
//! already holds the pulled data, and the next round would read the difference as a local edit,
//! stamp it with a fresh clock and push it over whatever another PC wrote since.
//!
//! So [`start`](super::round::start) saves a marker next to the old state before it hands out the
//! changes: the state the merge reached, and what each changed item must look like once applied.
//! The next round resolves it against the live config, item by item: an item that looks the way
//! its change left it carries on from the merged state, and any other (not applied, applied and
//! then edited) falls back to its old entry, which is the plain last-writer-wins path.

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
    let after = items(&applied(cfg, changes));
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

/// How many cameras `changes` add or change that wait for their password once applied: a new
/// camera, or one that now reaches another login. Passwords never sync.
pub fn need_password(cfg: &Config, changes: &[Change]) -> usize {
    let after = applied(cfg, changes);
    let changed = |id: &str| {
        changes.iter().any(|c| {
            matches!(c, Change::Upsert { kind: RecordKind::Camera, local_id, .. } if local_id == id)
        })
    };
    after
        .camera
        .iter()
        .filter(|c| c.needs_secret && changed(c.id.as_str()))
        .count()
}

fn applied(cfg: &Config, changes: &[Change]) -> Config {
    let mut copy = cfg.clone();
    apply(&mut copy, changes);
    copy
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

    /// The state to carry on from: `merged`, except that every item whose change `items` do not
    /// show goes back to its entry in `committed`, the state saved before the pull. The pull
    /// cursor then goes back too, so the remote versions of those items are listed again.
    pub fn resolve(self, committed: SyncState, items: &[LocalItem]) -> SyncState {
        let mut state = self.merged;
        let mut reverted = false;
        for e in self.expect.iter().filter(|e| !e.holds(items)) {
            let ids =
                [&committed, &state].map(|s| s.record_for(e.kind, &e.local_id).map(str::to_owned));
            for id in ids.into_iter().flatten() {
                match committed.records.get(&id) {
                    Some(old) => state.records.insert(id, old.clone()),
                    None => state.records.remove(&id),
                };
            }
            reverted = true;
        }
        if reverted {
            state.cursor = committed.cursor;
        }
        state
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
