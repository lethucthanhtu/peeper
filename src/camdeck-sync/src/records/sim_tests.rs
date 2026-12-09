//! Seeded simulation of several devices syncing through a last-writer-wins server.
//!
//! Every seed runs random edits, adds, deletes and partial syncs, then lets every device sync
//! until quiet and checks: all devices hold the same items, the server's live records are those
//! items, and one more round changes and pushes nothing. Merge alone is checked to be commutative
//! and idempotent.

use std::collections::BTreeMap;

use crate::RecordKind;
use crate::keyring::Keyring;

use super::Row;
use super::batch::{batches, mark_pushed, outgoing};
use super::envelope::{Binding, open_record};
use super::hlc::Hlc;
use super::merge::{Change, Codec, LocalItem, detect, merge, settle};
use super::open::{Opened, Pulled, open_rows, wanted};
use super::pace::{needs_full, pull_floor};
use super::state::SyncState;

const U: &str = "00000000-0000-4000-8000-0000000000bb";
const KINDS: &[RecordKind] = &[RecordKind::Camera];
const KEYS: &[&str] = &["a", "b", "c", "d", "e"];

/// Payload `key=value`; the key is the natural key and the local id.
struct Kv;

impl Codec for Kv {
    fn match_keys(&self, kind: RecordKind, payload: &[u8]) -> Vec<String> {
        self.local_id(kind, payload).into_iter().collect()
    }
    fn local_id(&self, _: RecordKind, payload: &[u8]) -> Option<String> {
        let text = std::str::from_utf8(payload).ok()?;
        text.split_once('=').map(|(k, _)| k.to_owned())
    }
}

/// xorshift64*, enough for test data.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next() % n as u64).unwrap_or(0)
    }
    fn uuid(&mut self) -> String {
        let a = self.next();
        let b = self.next();
        format!(
            "{:08x}-{:04x}-4{:03x}-8{:03x}-{:012x}",
            a >> 32,
            (a >> 16) & 0xffff,
            a & 0xfff,
            b >> 52,
            b & 0xffff_ffff_ffff
        )
    }
}

/// The server: one row per record id, replaced only by a higher stamp.
#[derive(Default)]
struct Server {
    rows: BTreeMap<String, Row>,
}

impl Server {
    fn put(&mut self, batch: &[Row]) {
        for row in batch {
            let newer = self
                .rows
                .get(&row.record_id)
                .is_none_or(|r| row.hlc > r.hlc);
            if newer {
                self.rows.insert(row.record_id.clone(), row.clone());
            }
        }
    }

    fn since(&self, floor: &str) -> Vec<Row> {
        self.rows
            .values()
            .filter(|r| r.hlc.as_str() > floor)
            .cloned()
            .collect()
    }

    fn live(&self, keyring: &Keyring) -> BTreeMap<String, String> {
        let mut out = BTreeMap::new();
        for row in self.rows.values().filter(|r| !r.deleted) {
            let hlc = Hlc::parse(&row.hlc).expect("hlc");
            let binding = Binding {
                kind: RecordKind::Camera,
                record_id: &row.record_id,
                user_id: U,
                hlc: &hlc,
            };
            let env = row.envelope.as_deref().expect("envelope");
            let text =
                String::from_utf8(open_record(keyring, binding, env).expect("open")).expect("utf8");
            let (k, v) = text.split_once('=').expect("kv");
            assert!(
                out.insert(k.to_owned(), v.to_owned()).is_none(),
                "two live records hold {k}"
            );
        }
        out
    }
}

struct Device {
    items: BTreeMap<String, String>,
    state: SyncState,
    first_round: bool,
}

impl Device {
    /// Merge versions as one pull, apply the plan and settle. Returns the number of changes.
    fn take(&mut self, mut rows: Vec<Pulled>, rng: &mut Rng) -> usize {
        rows.sort_by(|a, b| a.record_id.cmp(&b.record_id));
        let now = rows.iter().map(|r| r.hlc.ms()).max().unwrap_or(0);
        let opened = Opened {
            max_hlc: rows.iter().map(|r| r.hlc.clone()).max(),
            rows,
            unreadable: Vec::new(),
        };
        let mut clock = self.state.clock().expect("clock");
        let items = self.local();
        let plan = merge(&mut self.state, &items, opened, &Kv, &mut clock, now);
        let changes = plan.changes.len();
        for change in plan.changes {
            self.apply(change);
        }
        let items = self.local();
        settle(&mut self.state, &items, &mut clock, now, || rng.uuid());
        self.state.save_clock(&clock);
        changes
    }
}

/// What one round did.
#[derive(Debug, Default, PartialEq, Eq)]
struct Round {
    changes: usize,
    pushed: usize,
}

impl Device {
    fn new(rng: &mut Rng) -> Device {
        Device {
            items: BTreeMap::new(),
            state: SyncState::new(rng.uuid()),
            first_round: true,
        }
    }

    fn local(&self) -> Vec<LocalItem> {
        self.items
            .iter()
            .map(|(k, v)| LocalItem {
                kind: RecordKind::Camera,
                local_id: k.clone(),
                payload: format!("{k}={v}").into_bytes(),
            })
            .collect()
    }

    fn apply(&mut self, change: Change) {
        match change {
            Change::Upsert { payload, .. } => {
                let text = String::from_utf8(payload).expect("utf8");
                let (k, v) = text.split_once('=').expect("kv");
                self.items.insert(k.to_owned(), v.to_owned());
            }
            Change::Delete { local_id, .. } => {
                self.items.remove(&local_id);
            }
        }
    }

    /// One sync round. `push` false models a round whose upload failed.
    fn sync(
        &mut self,
        server: &mut Server,
        keyring: &Keyring,
        rng: &mut Rng,
        now: u64,
        push: bool,
    ) -> Round {
        let mut clock = self.state.clock().expect("clock");
        let items = self.local();
        detect(&mut self.state, &items, &mut clock, now);
        let full = needs_full(&self.state, self.first_round, now);
        let rows = match pull_floor(&self.state).filter(|_| !full) {
            Some(floor) => server.since(&floor),
            None => {
                let want = wanted(&self.state, &server.since(""), KINDS);
                want.iter().map(|id| server.rows[id].clone()).collect()
            }
        };
        let opened = open_rows(keyring, U, &rows, KINDS);
        let plan = merge(&mut self.state, &items, opened, &Kv, &mut clock, now);
        let changes = plan.changes.len();
        for change in plan.changes {
            self.apply(change);
        }
        let items = self.local();
        settle(&mut self.state, &items, &mut clock, now, || rng.uuid());
        if full {
            self.state.last_full_ms = Some(now);
            self.first_round = false;
        }
        let mut pushed = 0;
        if push {
            let out = outgoing(&self.state, &items, keyring, U).expect("outgoing");
            for batch in batches(out.rows) {
                server.put(&batch);
                mark_pushed(&mut self.state, &batch);
                pushed += batch.len();
            }
        }
        self.state.save_clock(&clock);
        Round { changes, pushed }
    }
}

fn edit(device: &mut Device, rng: &mut Rng) {
    let key = KEYS[rng.below(KEYS.len())];
    match rng.below(3) {
        0 => {
            device.items.remove(key);
        }
        _ => {
            device
                .items
                .insert(key.to_owned(), format!("v{}", rng.below(1000)));
        }
    }
}

/// Run one seed; returns the converged items.
fn run(seed: u64, devices: usize, steps: usize, order: &[usize]) {
    let mut rng = Rng(seed | 1);
    let keyring = Keyring::generate().expect("keyring");
    let mut server = Server::default();
    let mut fleet: Vec<Device> = (0..devices).map(|_| Device::new(&mut rng)).collect();
    let mut now = 1_700_000_000_000u64;
    for _ in 0..steps {
        now += 1 + rng.below(5_000) as u64;
        let d = rng.below(devices);
        match rng.below(4) {
            0 | 1 => edit(&mut fleet[d], &mut rng),
            2 => {
                fleet[d].sync(&mut server, &keyring, &mut rng, now, true);
            }
            _ => {
                fleet[d].sync(&mut server, &keyring, &mut rng, now, false);
            }
        }
    }
    // Settle: every device syncs, in the given order, until a whole pass is quiet.
    let mut quiet = false;
    for _ in 0..6 {
        let mut pass = Round::default();
        for &d in order {
            now += 1_000;
            let round = fleet[d].sync(&mut server, &keyring, &mut rng, now, true);
            pass.changes += round.changes;
            pass.pushed += round.pushed;
        }
        if pass == Round::default() {
            quiet = true;
            break;
        }
    }
    assert!(quiet, "seed {seed}: no quiet pass");
    let want = server.live(&keyring);
    for (i, device) in fleet.iter().enumerate() {
        assert_eq!(device.items, want, "seed {seed}: device {i} differs");
        assert_eq!(device.state.pending(), 0, "seed {seed}: device {i} queue");
    }
}

#[test]
fn devices_converge_and_stay_quiet() {
    for seed in 1..=60 {
        run(seed, 3, 40, &[0, 1, 2]);
        run(seed, 3, 40, &[2, 1, 0]);
    }
}

/// Merge alone, with one record per key: any order and any split of a set of versions ends at
/// the newest version of each record, and merging the same versions again changes nothing.
#[test]
fn merge_is_commutative_and_idempotent() {
    for seed in 1..=200u64 {
        let mut rng = Rng(seed);
        let writers: Vec<String> = (0..3).map(|_| rng.uuid()).collect();
        // One writer never makes the same stamp twice, so stamps are unique.
        let mut versions: Vec<Pulled> = Vec::new();
        while versions.len() < 12 {
            let r = rng.below(KEYS.len());
            let hlc = format!(
                "{:013}-{:06}-{}",
                1_000 + rng.below(50),
                rng.below(3),
                writers[rng.below(3)]
            );
            let hlc = Hlc::parse(&hlc).expect("hlc");
            let payload =
                (rng.below(4) > 0).then(|| format!("{}=v{}", KEYS[r], rng.below(99)).into_bytes());
            if versions.iter().all(|v| v.hlc != hlc) {
                versions.push(Pulled {
                    record_id: format!("r{r}"),
                    kind: RecordKind::Camera,
                    hlc,
                    payload,
                });
            }
        }
        let mut newest: BTreeMap<&str, &Pulled> = BTreeMap::new();
        for v in &versions {
            if newest
                .get(v.record_id.as_str())
                .is_none_or(|n| v.hlc > n.hlc)
            {
                newest.insert(&v.record_id, v);
            }
        }
        let want: BTreeMap<String, String> = newest
            .values()
            .filter_map(|v| v.payload.as_ref())
            .map(|p| {
                let (k, v) = std::str::from_utf8(p)
                    .expect("utf8")
                    .split_once('=')
                    .expect("kv");
                (k.to_owned(), v.to_owned())
            })
            .collect();

        let mut whole = Device::new(&mut rng);
        whole.take(versions.clone(), &mut rng);
        assert_eq!(whole.items, want, "seed {seed}: all at once");
        let again = whole.take(versions.clone(), &mut rng);
        assert_eq!(
            (again, whole.items == want),
            (0, true),
            "seed {seed}: idempotent"
        );

        // Shuffle and split.
        for i in (1..versions.len()).rev() {
            versions.swap(i, rng.below(i + 1));
        }
        let mut parts = Device::new(&mut rng);
        let mut rest = versions;
        while !rest.is_empty() {
            let n = 1 + rng.below(rest.len());
            let chunk: Vec<_> = rest.drain(..n).collect();
            parts.take(chunk, &mut rng);
        }
        assert_eq!(parts.items, want, "seed {seed}: shuffled");
    }
}

#[test]
fn a_delete_on_one_device_reaches_the_others() {
    let mut rng = Rng(7);
    let keyring = Keyring::generate().expect("keyring");
    let mut server = Server::default();
    let mut a = Device::new(&mut rng);
    let mut b = Device::new(&mut rng);
    a.items.insert("a".into(), "1".into());
    a.sync(&mut server, &keyring, &mut rng, 1_000, true);
    b.sync(&mut server, &keyring, &mut rng, 2_000, true);
    assert_eq!(b.items.get("a").map(String::as_str), Some("1"));
    a.items.remove("a");
    a.sync(&mut server, &keyring, &mut rng, 3_000, true);
    b.sync(&mut server, &keyring, &mut rng, 4_000, true);
    assert!(b.items.is_empty());
    assert!(server.live(&keyring).is_empty());
}

#[test]
fn offline_edits_merge_on_reconnect_by_newest_stamp() {
    let mut rng = Rng(9);
    let keyring = Keyring::generate().expect("keyring");
    let mut server = Server::default();
    let mut a = Device::new(&mut rng);
    let mut b = Device::new(&mut rng);
    a.items.insert("a".into(), "1".into());
    a.sync(&mut server, &keyring, &mut rng, 1_000, true);
    b.sync(&mut server, &keyring, &mut rng, 2_000, true);
    // Both edit offline; their rounds fail to upload. B edits later.
    a.items.insert("a".into(), "from-a".into());
    a.sync(&mut server, &keyring, &mut rng, 3_000, false);
    b.items.insert("a".into(), "from-b".into());
    b.items.insert("b".into(), "new".into());
    b.sync(&mut server, &keyring, &mut rng, 4_000, false);
    // Reconnect: A first, then B, then A again.
    a.sync(&mut server, &keyring, &mut rng, 5_000, true);
    b.sync(&mut server, &keyring, &mut rng, 6_000, true);
    a.sync(&mut server, &keyring, &mut rng, 7_000, true);
    assert_eq!(a.items, b.items);
    assert_eq!(a.items.get("a").map(String::as_str), Some("from-b"));
    assert_eq!(a.items.get("b").map(String::as_str), Some("new"));
}

#[test]
fn a_server_forged_tombstone_deletes_nothing() {
    let mut rng = Rng(11);
    let keyring = Keyring::generate().expect("keyring");
    let mut server = Server::default();
    let mut a = Device::new(&mut rng);
    let mut b = Device::new(&mut rng);
    a.items.insert("a".into(), "1".into());
    a.sync(&mut server, &keyring, &mut rng, 1_000, true);
    b.sync(&mut server, &keyring, &mut rng, 2_000, true);
    // The server flips the flag, drops the envelope and re-stamps the row.
    let id = server.rows.keys().next().cloned().expect("one record");
    let mut forged = server.rows[&id].clone();
    forged.deleted = true;
    forged.envelope = None;
    forged.hlc = format!("{:013}-000000-{}", 3_000, rng.uuid());
    server.put(&[forged]);
    let round = b.sync(&mut server, &keyring, &mut rng, 4_000, true);
    assert_eq!(round.changes, 0);
    assert_eq!(b.items.get("a").map(String::as_str), Some("1"));
    assert_eq!(b.state.unreadable.len(), 1);
}
