//! How a round carries the `secret` kind (ADR-0081) next to the config kinds.
//!
//! A password is never taken out of the sync because this device lacks it: a camera still waiting
//! for its password here, a password store that failed, or the user turning "Sync camera
//! passwords" off all leave the other devices' copies alone. So the round never tombstones a
//! secret record ([`detect_keeping`]), and pulled secrets are held apart from the config changes
//! ([`split`]) until the app has applied those, when the camera they are for is known.

use std::collections::BTreeSet;

use camdeck_config::model::Config;
use camdeck_sync::RecordKind;
use camdeck_sync::records::merge::{Change, LocalItem, detect};
use camdeck_sync::records::state::digest;
use camdeck_sync::records::{HlcClock, SyncState};

use super::applying::Expect;
use super::mapper::{KINDS, items};

/// What a round syncs from this device: the config, and the camera passwords and cloud sign-ins
/// when the user lets passwords sync.
pub struct Local<'a> {
    pub cfg: &'a Config,
    /// One item per camera password or cloud sign-in to sync, or `None` while passwords do not
    /// sync.
    pub secrets: Option<Vec<LocalItem>>,
}

impl<'a> From<&'a Config> for Local<'a> {
    /// The config alone, without passwords.
    fn from(cfg: &'a Config) -> Local<'a> {
        Local { cfg, secrets: None }
    }
}

impl Local<'_> {
    /// Every synced item: the config's, then the passwords.
    pub fn items(&self) -> Vec<LocalItem> {
        let mut all = items(self.cfg);
        all.extend(self.secrets.iter().flatten().cloned());
        all
    }

    /// The kinds this round pulls. Without passwords, secret rows are not even fetched.
    pub fn kinds(&self) -> Vec<RecordKind> {
        let mut kinds = KINDS.to_vec();
        if self.secrets.is_some() {
            kinds.push(RecordKind::Secret);
        }
        kinds
    }
}

/// [`detect`], except that a secret record whose password `local` lacks is left as it is rather
/// than tombstoned.
pub fn detect_keeping(
    state: &mut SyncState,
    local: &[LocalItem],
    clock: &mut HlcClock,
    now_ms: u64,
) {
    let have: BTreeSet<&str> = local
        .iter()
        .filter(|i| i.kind == RecordKind::Secret)
        .map(|i| i.local_id.as_str())
        .collect();
    let missing: Vec<String> = state
        .records
        .iter()
        .filter(|(_, e)| {
            e.kind == RecordKind::Secret && e.live_local().is_some_and(|id| !have.contains(id))
        })
        .map(|(id, _)| id.clone())
        .collect();
    let held: Vec<_> = missing
        .iter()
        .filter_map(|id| state.records.remove_entry(id))
        .collect();
    detect(state, local, clock, now_ms);
    state.records.extend(held);
}

/// `changes` split into the config's and the passwords'. A pulled delete of a password is
/// dropped: a password is only ever replaced, never removed from a device by the sync.
pub fn split(changes: Vec<Change>) -> (Vec<Change>, Vec<Change>) {
    let (mut config, mut upserts) = (Vec::new(), Vec::new());
    for c in changes {
        match c {
            Change::Upsert {
                kind: RecordKind::Secret,
                ..
            } => upserts.push(c),
            Change::Delete {
                kind: RecordKind::Secret,
                ..
            } => {}
            c => config.push(c),
        }
    }
    (config, upserts)
}

/// What the apply marker expects of each held password. A password is applied only after
/// the marker is replaced, and a local item is salted per device so it never shows the pulled
/// digest: a stop before then always puts the record back and pulls it again.
pub fn marker_expects(secrets: &[Change]) -> Vec<Expect> {
    secrets
        .iter()
        .filter_map(|c| match c {
            Change::Upsert {
                kind,
                local_id,
                payload,
            } => Some(Expect {
                kind: *kind,
                local_id: local_id.clone(),
                digest: Some(digest(payload)),
            }),
            Change::Delete { .. } => None,
        })
        .collect()
}
