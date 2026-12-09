//! Edit detection, last-writer-wins merge and adoption of new local items (ADR-0063).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::RecordKind;

use super::hlc::HlcClock;
use super::open::Opened;
use super::state::{Entry, SyncState, digest};

/// What the engine needs to know about payloads of each kind. The app implements it; the engine
/// never parses a payload itself.
pub trait Codec {
    /// Natural keys of a payload, used to match a remote record to a local item it has never been
    /// mapped to (first sync, or the same camera added on two devices). Compared on this device
    /// only, after decrypting.
    fn match_keys(&self, kind: RecordKind, payload: &[u8]) -> Vec<String>;

    /// Local id a remote payload becomes when it is new on this device, or `None` when the
    /// payload cannot be used here.
    fn local_id(&self, kind: RecordKind, payload: &[u8]) -> Option<String>;

    /// Two payloads mean the same item content.
    fn same(&self, _kind: RecordKind, a: &[u8], b: &[u8]) -> bool {
        a == b
    }
}

/// One local item of a synced kind, as the app sees it now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalItem {
    /// Record kind.
    pub kind: RecordKind,
    /// Stable local id (a `DeviceId`, or `prefs`).
    pub local_id: String,
    /// Payload the item would sync as.
    pub payload: Vec<u8>,
}

/// A change the app applies to its local config.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// Create or replace the item `local_id` with `payload`.
    Upsert {
        /// Record kind.
        kind: RecordKind,
        /// Local id the item has, or gets.
        local_id: String,
        /// Decrypted payload.
        payload: Vec<u8>,
    },
    /// Remove the item `local_id`.
    Delete {
        /// Record kind.
        kind: RecordKind,
        /// Local id of the item.
        local_id: String,
    },
}

/// The outcome of [`merge`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plan {
    /// Local changes, at most one per item.
    pub changes: Vec<Change>,
    /// Remote versions taken in.
    pub applied: usize,
    /// Local versions replaced by a different remote version before they were pushed.
    pub conflicts: usize,
    /// Records that cannot be opened on this device, in total.
    pub unreadable: usize,
}

type ItemKey = (RecordKind, String);

/// Stamp local edits and deletes made since the last round, and queue them. Returns how many
/// were stamped. Runs offline too; with no state nothing is ever inferred deleted.
pub fn detect(
    state: &mut SyncState,
    items: &[LocalItem],
    clock: &mut HlcClock,
    now_ms: u64,
) -> usize {
    let index = by_local(items);
    let mut stamped = 0;
    for entry in state.records.values_mut() {
        let Some(local) = entry.live_local().map(str::to_owned) else {
            continue;
        };
        let current = index.get(&(entry.kind, local)).map(|i| digest(&i.payload));
        match (current, entry.digest.as_deref()) {
            (Some(now), None) => entry.digest = Some(now),
            (Some(now), Some(synced)) if now != synced => {
                entry.hlc = clock.stamp(now_ms).to_string();
                entry.digest = Some(now);
                entry.dirty = true;
                stamped += 1;
            }
            (None, Some(_)) => {
                *entry = tombstone(entry.kind, clock, now_ms);
                stamped += 1;
            }
            // Unchanged, or a remote version not applied yet (see `settle`).
            _ => {}
        }
    }
    stamped
}

/// Merge opened rows into the state, last-writer-wins per record.
///
/// A pulled version at or below the stamp kept for its record is a replay, a rollback or our own
/// echo and is ignored. A remote record never seen here is matched to a local item by its record
/// mapping, then by natural key, then becomes a new item. When two live records hold one item,
/// the smaller record id survives and the other is tombstoned; the newer content is kept.
pub fn merge(
    state: &mut SyncState,
    items: &[LocalItem],
    opened: Opened,
    codec: &dyn Codec,
    clock: &mut HlcClock,
    now_ms: u64,
) -> Plan {
    let mut m = Merger::new(state, items, codec, clock, now_ms);
    // The cursor never passes the local clock: a stamp ahead of it, forged by the server or
    // written by a skewed device, would otherwise move the next pull's floor past every row
    // written meanwhile. Rows ahead of the clock are pulled again until it catches up, and
    // are ignored as replays.
    if let Some(max) = opened.max_hlc {
        let max = max.capped_at(now_ms).to_string();
        if m.state.cursor.as_ref().is_none_or(|c| &max > c) {
            m.state.cursor = Some(max);
        }
    }
    m.state.unreadable.extend(opened.unreadable);
    for row in opened.rows {
        if m.clock.observe(&row.hlc, now_ms).is_err() {
            m.state.unreadable.insert(row.record_id);
            continue;
        }
        m.state.unreadable.remove(&row.record_id);
        let hlc = row.hlc.to_string();
        if m.state
            .records
            .get(&row.record_id)
            .is_some_and(|e| hlc.as_str() <= e.hlc.as_str())
        {
            continue;
        }
        match row.payload {
            None => m.take_tombstone(row.record_id, row.kind, hlc),
            Some(payload) => m.take_live(row.record_id, row.kind, hlc, payload),
        }
    }
    let unreadable = m.state.unreadable.len();
    Plan {
        changes: m.changes.into_values().collect(),
        applied: m.applied,
        conflicts: m.conflicts,
        unreadable,
    }
}

/// After the plan was applied: take the applied payloads as synced and adopt local items no record
/// holds yet as new, queued records. `new_id` makes a random record id. Returns how many items
/// were adopted. Call it only after a successful pull and merge, so a first sync matches remote
/// records before it creates any.
pub fn settle(
    state: &mut SyncState,
    items: &[LocalItem],
    clock: &mut HlcClock,
    now_ms: u64,
    mut new_id: impl FnMut() -> String,
) -> usize {
    let index = by_local(items);
    let mut lost = Vec::new();
    let mut mapped = BTreeSet::new();
    for (id, entry) in &mut state.records {
        let Some(local) = entry.live_local().map(str::to_owned) else {
            continue;
        };
        let key = (entry.kind, local);
        match index.get(&key) {
            Some(item) if entry.digest.is_none() => entry.digest = Some(digest(&item.payload)),
            // A remote version the app did not take: forget it, so the next full reconcile
            // fetches it again.
            None if entry.digest.is_none() => lost.push(id.clone()),
            _ => {}
        }
        mapped.insert(key);
    }
    for id in lost {
        state.records.remove(&id);
    }
    let mut adopted = 0;
    for item in items {
        if mapped.contains(&(item.kind, item.local_id.clone())) {
            continue;
        }
        let entry = Entry {
            kind: item.kind,
            local_id: Some(item.local_id.clone()),
            hlc: clock.stamp(now_ms).to_string(),
            deleted: false,
            digest: Some(digest(&item.payload)),
            dirty: true,
        };
        state.records.insert(new_id(), entry);
        mapped.insert((item.kind, item.local_id.clone()));
        adopted += 1;
    }
    adopted
}

fn by_local(items: &[LocalItem]) -> HashMap<ItemKey, &LocalItem> {
    items
        .iter()
        .map(|i| ((i.kind, i.local_id.clone()), i))
        .collect()
}

fn tombstone(kind: RecordKind, clock: &mut HlcClock, now_ms: u64) -> Entry {
    Entry {
        kind,
        local_id: None,
        hlc: clock.stamp(now_ms).to_string(),
        deleted: true,
        digest: None,
        dirty: true,
    }
}

/// Working set of one merge.
struct Merger<'a> {
    state: &'a mut SyncState,
    codec: &'a dyn Codec,
    clock: &'a mut HlcClock,
    now_ms: u64,
    /// Local payloads as they will be after the planned changes (`None`: deleted).
    view: HashMap<ItemKey, Option<Vec<u8>>>,
    /// Natural key -> local id, per kind.
    keys: HashMap<(RecordKind, String), String>,
    changes: BTreeMap<ItemKey, Change>,
    applied: usize,
    conflicts: usize,
}

impl<'a> Merger<'a> {
    fn new(
        state: &'a mut SyncState,
        items: &[LocalItem],
        codec: &'a dyn Codec,
        clock: &'a mut HlcClock,
        now_ms: u64,
    ) -> Merger<'a> {
        let mut m = Merger {
            state,
            codec,
            clock,
            now_ms,
            view: HashMap::new(),
            keys: HashMap::new(),
            changes: BTreeMap::new(),
            applied: 0,
            conflicts: 0,
        };
        for item in items {
            m.view.insert(
                (item.kind, item.local_id.clone()),
                Some(item.payload.clone()),
            );
            m.index_keys(item.kind, &item.local_id, &item.payload);
        }
        m
    }

    fn index_keys(&mut self, kind: RecordKind, local_id: &str, payload: &[u8]) {
        for key in self.codec.match_keys(kind, payload) {
            self.keys
                .entry((kind, key))
                .or_insert_with(|| local_id.to_owned());
        }
    }

    /// Forget the natural keys of an item that is deleted or about to be re-keyed, so a record
    /// that later holds one of them is not merged into it.
    fn unindex(&mut self, kind: RecordKind, local_id: &str) {
        self.keys.retain(|(k, _), v| !(*k == kind && v == local_id));
    }

    fn take_tombstone(&mut self, id: String, kind: RecordKind, hlc: String) {
        if let Some(entry) = self.state.records.get(&id) {
            if entry.dirty && !entry.deleted {
                self.conflicts += 1;
            }
            if let Some(local) = entry.live_local().map(str::to_owned) {
                self.unindex(kind, &local);
                let key = (kind, local.clone());
                self.view.insert(key.clone(), None);
                self.changes.insert(
                    key,
                    Change::Delete {
                        kind,
                        local_id: local,
                    },
                );
            }
        }
        let entry = Entry {
            kind,
            local_id: None,
            hlc,
            deleted: true,
            digest: None,
            dirty: false,
        };
        self.state.records.insert(id, entry);
        self.applied += 1;
    }

    fn take_live(&mut self, id: String, kind: RecordKind, hlc: String, payload: Vec<u8>) {
        let known = self
            .state
            .records
            .get(&id)
            .and_then(|e| e.live_local().map(str::to_owned));
        let target = known
            .clone()
            .or_else(|| self.key_match(kind, &payload))
            .or_else(|| self.codec.local_id(kind, &payload));
        let Some(target) = target else {
            self.state.unreadable.insert(id);
            return;
        };
        let other = self
            .state
            .record_for(kind, &target)
            .filter(|r| *r != id)
            .map(str::to_owned);
        let holder = other.as_ref().or(known.as_ref().map(|_| &id));
        let holder_entry = holder.and_then(|h| self.state.records.get(h));
        // A newer version of the same item under another record keeps the local content.
        let remote_kept = holder_entry
            .filter(|_| other.is_some())
            .is_none_or(|e| e.hlc.as_str() < hlc.as_str());
        let unsynced = holder_entry.is_none_or(|e| e.dirty);
        let key = (kind, target.clone());
        let local = self.view.get(&key).cloned().flatten();
        let differs = local
            .as_deref()
            .is_none_or(|l| !self.codec.same(kind, l, &payload));
        if remote_kept && unsynced && local.is_some() && differs {
            self.conflicts += 1;
        }

        let live = |hlc: String, dirty: bool| Entry {
            kind,
            local_id: Some(target.clone()),
            hlc,
            deleted: false,
            digest: None,
            dirty,
        };
        match other {
            None => {
                self.state.records.insert(id, live(hlc, false));
            }
            Some(other) => {
                let (survivor, loser) = if id < other {
                    (id.clone(), other.clone())
                } else {
                    (other.clone(), id.clone())
                };
                let gone = tombstone(kind, self.clock, self.now_ms);
                self.state.records.insert(loser, gone);
                // The survivor is pushed again, stamped after the loser's tombstone: a device
                // that pulls the tombstone pulls the survivor with it and, as the survivor sorts
                // first, moves the item over instead of deleting it.
                let fresh = self.clock.stamp(self.now_ms).to_string();
                self.state.records.insert(survivor, live(fresh, true));
            }
        }

        if remote_kept && differs {
            self.unindex(kind, &target);
            self.index_keys(kind, &target, &payload);
            self.view.insert(key.clone(), Some(payload.clone()));
            self.changes.insert(
                key,
                Change::Upsert {
                    kind,
                    local_id: target,
                    payload,
                },
            );
        }
        self.applied += 1;
    }

    fn key_match(&self, kind: RecordKind, payload: &[u8]) -> Option<String> {
        self.codec
            .match_keys(kind, payload)
            .into_iter()
            .find_map(|k| self.keys.get(&(kind, k)).cloned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::records::hlc::Hlc;
    use crate::records::open::Pulled;

    const W: &str = "00000000-0000-4000-8000-000000000001";
    const R: &str = "00000000-0000-4000-8000-000000000002";

    /// Payload `key=value`; the key is the natural key and the local id.
    struct Kv;

    impl Codec for Kv {
        fn match_keys(&self, _: RecordKind, payload: &[u8]) -> Vec<String> {
            self.local_id(RecordKind::Camera, payload)
                .into_iter()
                .collect()
        }
        fn local_id(&self, _: RecordKind, payload: &[u8]) -> Option<String> {
            let text = std::str::from_utf8(payload).ok()?;
            text.split_once('=').map(|(k, _)| k.to_owned())
        }
    }

    fn item(kv: &str) -> LocalItem {
        LocalItem {
            kind: RecordKind::Camera,
            local_id: kv.split_once('=').map_or(kv, |(k, _)| k).to_owned(),
            payload: kv.as_bytes().to_vec(),
        }
    }

    fn hlc(ms: u64) -> Hlc {
        Hlc::parse(&format!("{ms:013}-000000-{R}")).expect("hlc")
    }

    fn pulled(id: &str, ms: u64, payload: Option<&str>) -> Pulled {
        Pulled {
            record_id: id.to_owned(),
            kind: RecordKind::Camera,
            hlc: hlc(ms),
            payload: payload.map(|p| p.as_bytes().to_vec()),
        }
    }

    fn opened(rows: Vec<Pulled>) -> Opened {
        Opened {
            max_hlc: rows.iter().map(|r| r.hlc.clone()).max(),
            rows,
            unreadable: Vec::new(),
        }
    }

    struct Dev {
        state: SyncState,
        clock: HlcClock,
        next: u32,
    }

    impl Dev {
        fn new() -> Dev {
            let state = SyncState::new(W.to_owned());
            let clock = state.clock().expect("clock");
            Dev {
                state,
                clock,
                next: 0,
            }
        }

        fn merge(&mut self, items: &[LocalItem], rows: Vec<Pulled>) -> Plan {
            self.merge_with(&Kv, items, rows)
        }

        fn merge_with(
            &mut self,
            codec: &dyn Codec,
            items: &[LocalItem],
            rows: Vec<Pulled>,
        ) -> Plan {
            merge(
                &mut self.state,
                items,
                opened(rows),
                codec,
                &mut self.clock,
                100,
            )
        }

        fn settle(&mut self, items: &[LocalItem]) -> usize {
            let next = &mut self.next;
            settle(&mut self.state, items, &mut self.clock, 100, || {
                *next += 1;
                format!("local-{next}")
            })
        }
    }

    #[test]
    fn first_sync_matches_by_natural_key_and_remote_wins() {
        let mut dev = Dev::new();
        let items = [item("a=mine"), item("b=only-here")];
        let plan = dev.merge(&items, vec![pulled("r1", 50, Some("a=theirs"))]);
        assert_eq!(
            plan.changes,
            [Change::Upsert {
                kind: RecordKind::Camera,
                local_id: "a".to_owned(),
                payload: b"a=theirs".to_vec(),
            }]
        );
        assert_eq!(plan.conflicts, 1);
        let after = [item("a=theirs"), item("b=only-here")];
        assert_eq!(dev.settle(&after), 1);
        assert_eq!(dev.state.record_for(RecordKind::Camera, "a"), Some("r1"));
        assert_eq!(
            dev.state.record_for(RecordKind::Camera, "b"),
            Some("local-1")
        );
        assert!(!dev.state.records["r1"].dirty);
        assert!(dev.state.records["local-1"].dirty);
    }

    #[test]
    fn equal_payloads_are_not_conflicts_and_change_nothing() {
        let mut dev = Dev::new();
        let plan = dev.merge(&[item("a=x")], vec![pulled("r1", 50, Some("a=x"))]);
        assert!(plan.changes.is_empty());
        assert_eq!((plan.applied, plan.conflicts), (1, 0));
    }

    #[test]
    fn replays_and_rollbacks_are_ignored() {
        let mut dev = Dev::new();
        dev.merge(&[], vec![pulled("r1", 50, Some("a=new"))]);
        dev.settle(&[item("a=new")]);
        for ms in [50, 40] {
            let plan = dev.merge(&[item("a=new")], vec![pulled("r1", ms, Some("a=old"))]);
            assert!(plan.changes.is_empty());
            assert_eq!(plan.applied, 0);
        }
    }

    #[test]
    fn local_edit_is_stamped_and_a_newer_remote_edit_replaces_it() {
        let mut dev = Dev::new();
        dev.merge(&[], vec![pulled("r1", 50, Some("a=1"))]);
        dev.settle(&[item("a=1")]);
        assert_eq!(dev.state.pending(), 0);
        assert_eq!(dev.state.records["r1"].hlc, hlc(50).to_string());
        assert_eq!(
            detect(&mut dev.state, &[item("a=2")], &mut dev.clock, 60),
            1
        );
        assert!(dev.state.records["r1"].dirty);
        let stamped = dev.state.records["r1"].hlc.clone();
        assert!(stamped > hlc(50).to_string());
        let plan = dev.merge(&[item("a=2")], vec![pulled("r1", 9_000, Some("a=3"))]);
        assert_eq!(plan.conflicts, 1);
        assert!(!dev.state.records["r1"].dirty);
    }

    #[test]
    fn delete_and_revive_follow_the_newer_stamp() {
        let mut dev = Dev::new();
        dev.merge(&[], vec![pulled("r1", 50, Some("a=1"))]);
        dev.settle(&[item("a=1")]);
        let plan = dev.merge(&[item("a=1")], vec![pulled("r1", 60, None)]);
        assert_eq!(
            plan.changes,
            [Change::Delete {
                kind: RecordKind::Camera,
                local_id: "a".to_owned(),
            }]
        );
        dev.settle(&[]);
        let plan = dev.merge(&[], vec![pulled("r1", 70, Some("a=back"))]);
        assert!(matches!(&plan.changes[..], [Change::Upsert { local_id, .. }] if local_id == "a"));
    }

    #[test]
    fn a_vanished_synced_item_becomes_a_tombstone() {
        let mut dev = Dev::new();
        dev.merge(&[], vec![pulled("r1", 50, Some("a=1"))]);
        dev.settle(&[item("a=1")]);
        assert_eq!(detect(&mut dev.state, &[], &mut dev.clock, 60), 1);
        let entry = &dev.state.records["r1"];
        assert!(entry.deleted && entry.dirty && entry.local_id.is_none());
    }

    #[test]
    fn with_no_state_nothing_is_inferred_deleted() {
        let mut dev = Dev::new();
        assert_eq!(detect(&mut dev.state, &[], &mut dev.clock, 60), 0);
        assert!(dev.state.records.is_empty());
    }

    #[test]
    fn remote_duplicates_collapse_to_the_smaller_record_id() {
        let mut dev = Dev::new();
        dev.merge(&[], vec![pulled("r5", 50, Some("a=1"))]);
        dev.settle(&[item("a=1")]);
        // The same item added on another device before it synced, under a smaller id and newer.
        let plan = dev.merge(&[item("a=1")], vec![pulled("r2", 60, Some("a=2"))]);
        assert_eq!(plan.changes.len(), 1);
        assert_eq!(dev.state.record_for(RecordKind::Camera, "a"), Some("r2"));
        let (loser, survivor) = (&dev.state.records["r5"], &dev.state.records["r2"]);
        assert!(loser.deleted && loser.dirty);
        assert!(survivor.dirty && survivor.hlc > loser.hlc);
    }

    #[test]
    fn an_older_duplicate_keeps_local_content_under_the_smaller_id() {
        let mut dev = Dev::new();
        dev.merge(&[], vec![pulled("r5", 50, Some("a=1"))]);
        dev.settle(&[item("a=1")]);
        let plan = dev.merge(&[item("a=1")], vec![pulled("r2", 40, Some("a=old"))]);
        assert!(plan.changes.is_empty());
        assert_eq!(dev.state.record_for(RecordKind::Camera, "a"), Some("r2"));
        assert!(dev.state.records["r2"].dirty);
        assert!(dev.state.records["r5"].deleted);
    }

    #[test]
    fn unusable_payloads_and_far_future_stamps_are_unreadable() {
        let mut dev = Dev::new();
        let far = Pulled {
            hlc: hlc(100 + crate::records::hlc::MAX_AHEAD_MS + 1),
            ..pulled("r2", 0, Some("b=1"))
        };
        let plan = dev.merge(&[], vec![pulled("r1", 50, Some("no key")), far]);
        assert!(plan.changes.is_empty());
        assert_eq!(plan.unreadable, 2);
    }

    #[test]
    fn an_unapplied_remote_version_is_forgotten_for_refetch() {
        let mut dev = Dev::new();
        dev.merge(&[], vec![pulled("r1", 50, Some("a=1"))]);
        dev.settle(&[]);
        assert!(!dev.state.records.contains_key("r1"));
    }

    #[test]
    fn cursor_moves_to_the_highest_pulled_stamp_only() {
        let mut dev = Dev::new();
        dev.merge(&[], vec![pulled("r1", 50, Some("a=1"))]);
        dev.merge(&[], vec![pulled("r1", 20, Some("a=1"))]);
        assert_eq!(dev.state.cursor, Some(hlc(50).to_string()));
    }

    /// Payload `id|host`: the local id differs from the natural key, as with cameras.
    struct Host;

    impl Codec for Host {
        fn match_keys(&self, _: RecordKind, payload: &[u8]) -> Vec<String> {
            let text = std::str::from_utf8(payload).unwrap_or_default();
            text.split_once('|')
                .map(|(_, host)| host.to_owned())
                .into_iter()
                .collect()
        }
        fn local_id(&self, _: RecordKind, payload: &[u8]) -> Option<String> {
            let text = std::str::from_utf8(payload).ok()?;
            text.split_once('|').map(|(id, _)| id.to_owned())
        }
    }

    fn x_at_h1() -> LocalItem {
        LocalItem {
            kind: RecordKind::Camera,
            local_id: "x".to_owned(),
            payload: b"x|h1".to_vec(),
        }
    }

    /// A device that holds `x|h1` under record `r1`, then merges `rows`.
    fn host_merge(rows: Vec<Pulled>) -> Plan {
        let mut dev = Dev::new();
        dev.merge_with(&Host, &[], vec![pulled("r1", 50, Some("x|h1"))]);
        dev.settle(&[x_at_h1()]);
        dev.merge_with(&Host, &[x_at_h1()], rows)
    }

    fn upserts(plan: &Plan) -> Vec<(&str, &[u8])> {
        plan.changes
            .iter()
            .filter_map(|c| match c {
                Change::Upsert {
                    local_id, payload, ..
                } => Some((local_id.as_str(), payload.as_slice())),
                Change::Delete { .. } => None,
            })
            .collect()
    }

    #[test]
    fn a_re_keyed_item_no_longer_matches_its_old_natural_key() {
        // r1 moves x from host h1 to h2; r9 is another item that now holds host h1.
        let rows = vec![
            pulled("r1", 60, Some("x|h2")),
            pulled("r9", 61, Some("y|h1")),
        ];
        let plan = host_merge(rows);
        assert_eq!(
            upserts(&plan),
            [("x", &b"x|h2"[..]), ("y", &b"y|h1"[..])],
            "r9 must become its own item, not collapse into x"
        );
        assert_eq!(plan.applied, 2);
    }

    #[test]
    fn a_deleted_item_no_longer_matches_its_natural_key() {
        let rows = vec![pulled("r1", 60, None), pulled("r9", 61, Some("y|h1"))];
        let plan = host_merge(rows);
        assert!(plan.changes.iter().any(|c| matches!(
            c,
            Change::Delete { local_id, .. } if local_id == "x"
        )));
        assert_eq!(upserts(&plan), [("y", &b"y|h1"[..])]);
    }

    #[test]
    fn far_future_stamps_cannot_push_the_cursor_past_now() {
        use crate::records::hlc::MAX_AHEAD_MS;
        use crate::records::pace::pull_floor;

        const NOW: u64 = 1_700_000_000_000;
        let mut dev = Dev::new();
        // A row too far ahead for the clock, a readable one inside the allowed skew, and an
        // unreadable one far ahead (it only shows up in `max_hlc`).
        let refused = pulled("r2", NOW + MAX_AHEAD_MS + 1, Some("b=1"));
        let skewed = pulled("r3", NOW + MAX_AHEAD_MS - 1, Some("c=1"));
        let unreadable_max = hlc(NOW + 10 * MAX_AHEAD_MS);
        let rows = vec![pulled("r1", NOW - 1_000, Some("a=1")), refused, skewed];
        let pulled_rows = Opened {
            rows,
            unreadable: vec!["r4".to_owned()],
            max_hlc: Some(unreadable_max),
        };
        let mut state = SyncState::new(W.to_owned());
        let mut clock = state.clock().expect("clock");
        merge(&mut state, &[], pulled_rows, &Kv, &mut clock, NOW);
        let cursor = Hlc::parse(state.cursor.as_deref().expect("cursor")).expect("hlc");
        assert!(cursor.ms() <= NOW, "cursor at {}", cursor.ms());
        // The next incremental pull still reaches a row another device writes right after.
        let floor = pull_floor(&state).expect("floor");
        assert!(hlc(NOW + 5_000).to_string() > floor);
        assert!(hlc(NOW - 1_000).to_string() > floor);
    }
}
