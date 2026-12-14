//! Edits the user makes while a pull is in flight (ADR-0063, "Applying pulled changes").
//!
//! A round reads the config when it starts, pulls and merges for as long as the network takes,
//! and the app applies the plan to whatever the config is by then. A camera edited or deleted in
//! that time would be overwritten by the stale plan, and the round would then take the result as
//! synced, so the edit would be lost for good.
//!
//! [`Base`] remembers what each item looked like when the pull began. [`Base::keep_edits`] drops
//! the changes whose item is no longer like that, and [`rewind`] makes the round push the item
//! the user kept instead of treating the remote version as the synced one.

use std::collections::BTreeMap;

use camdeck_sync::RecordKind;
use camdeck_sync::records::SyncState;
use camdeck_sync::records::merge::{Change, LocalItem};
use camdeck_sync::records::state::{Entry, digest};

use super::applying::Expect;

/// A digest of one item's payload per `(kind, local id)`, as the pull began.
#[derive(Debug, Clone, Default)]
pub struct Base(Option<BTreeMap<(RecordKind, String), String>>);

fn live_digest(items: &[LocalItem], kind: RecordKind, local_id: &str) -> Option<String> {
    items
        .iter()
        .find(|i| i.kind == kind && i.local_id == local_id)
        .map(|i| digest(&i.payload))
}

fn key_of(change: &Change) -> (RecordKind, &str) {
    match change {
        Change::Upsert { kind, local_id, .. } | Change::Delete { kind, local_id } => {
            (*kind, local_id)
        }
    }
}

impl Base {
    /// What `items` look like now.
    pub fn of(items: &[LocalItem]) -> Base {
        Base(Some(
            items
                .iter()
                .map(|i| ((i.kind, i.local_id.clone()), digest(&i.payload)))
                .collect(),
        ))
    }

    /// A base that keeps every change (a plan that was not made by a pull).
    pub fn unguarded() -> Base {
        Base(None)
    }

    /// The digest the item had, `None` if it did not exist.
    fn digest_of(&self, kind: RecordKind, local_id: &str) -> Option<&str> {
        self.0
            .as_ref()?
            .get(&(kind, local_id.to_owned()))
            .map(String::as_str)
    }

    /// Whether `live` holds the item otherwise than it was when the pull began.
    pub(super) fn edited(&self, live: &[LocalItem], kind: RecordKind, local_id: &str) -> bool {
        self.0.is_some()
            && live_digest(live, kind, local_id).as_deref() != self.digest_of(kind, local_id)
    }

    /// `changes` without those for an item the user changed since the pull began.
    pub fn keep_edits(&self, live: &[LocalItem], changes: Vec<Change>) -> Vec<Change> {
        changes
            .into_iter()
            .filter(|c| {
                let (kind, local_id) = key_of(c);
                !self.edited(live, kind, local_id)
            })
            .collect()
    }
}

/// Makes `state`, the merged state, treat each item the user changed over a pulled change as a
/// local edit: its synced version becomes what the change would have left (or, for a delete the
/// user edited over, the item is live again with the digest it had), so the next detection
/// stamps the live item as newer than the remote one and queues it. `committed` is the state
/// from before the merge, `local` the config after the app applied what it took. Returns how
/// many items were put back.
pub fn rewind(
    state: &mut SyncState,
    committed: &SyncState,
    local: &[LocalItem],
    expect: &[Expect],
    base: &Base,
) -> usize {
    let mut rewound = 0;
    for e in expect {
        let live = live_digest(local, e.kind, &e.local_id);
        if live == e.digest || !base.edited(local, e.kind, &e.local_id) {
            continue;
        }
        let holds = |r: &Entry| r.kind == e.kind && r.live_local() == Some(e.local_id.as_str());
        match &e.digest {
            Some(taken) => {
                if let Some(entry) = state.records.values_mut().find(|r| holds(r)) {
                    entry.digest = Some(taken.clone());
                    rewound += 1;
                }
            }
            None => {
                let Some((id, was)) = committed.records.iter().find(|(_, r)| holds(r)) else {
                    continue;
                };
                let hlc = state.records.get(id).map_or(&was.hlc, |r| &r.hlc).clone();
                state.records.insert(
                    id.clone(),
                    Entry {
                        hlc,
                        deleted: false,
                        digest: base.digest_of(e.kind, &e.local_id).map(str::to_owned),
                        dirty: false,
                        ..was.clone()
                    },
                );
                rewound += 1;
            }
        }
    }
    rewound
}
