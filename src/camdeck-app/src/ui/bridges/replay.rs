//! Sign-ins pulled from another device that this device still has to replay (ADR-0083), kept in
//! `bridge-replay.json` so a restart does not forget them, and the "Sign in" button's prefill.
//!
//! The file holds names only (bridge, account id, state). The values stay in the credential
//! store under `bridge-login/<bridge>/<account>/<field>`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use camdeck_config::paths::DataDir;
use camdeck_core::secret::{SecretError, SecretStore};
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};

use crate::record_sync::bridge_login::{PulledLogin, allowed_fields, login_ref};

const FILE: &str = "bridge-replay.json";

/// Pulled sign-ins waiting per bridge. More are ignored, so forged records cannot queue many.
const MAX_PER_BRIDGE: usize = 4;

/// EZVIZ API hosts a pulled `region` may name. Empty means the default host. Anything else is
/// refused without a request, so a synced value can never steer a sign-in to another host.
const EZVIZ_REGIONS: [&str; 6] = [
    "",
    "apiieu.ezvizlife.com",
    "apiius.ezvizlife.com",
    "apiias.ezvizlife.com",
    "apiisa.ezvizlife.com",
    "apiirus.ezvizru.com",
];

/// Where a pulled sign-in stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    /// Not tried yet.
    Waiting,
    /// The bridge was off and was turned on; the sign-in waits for it.
    Enabling,
    /// The one automatic sign-in ran (or could not). It is never tried again.
    Tried,
    /// The account is signed in on this device (it has stored credentials). Kept so the sign-in
    /// is never offered again.
    Done,
}

/// One pulled sign-in. Names only.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub bridge: String,
    pub account: String,
    pub stage: Stage,
}

/// The pulled sign-ins of this data folder.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ledger {
    pub entries: Vec<Entry>,
    /// Whether [`Ledger::reopen_shells`] ran. Files from 0.5.55 and older lack it.
    #[serde(default)]
    pub shells_checked: bool,
}

fn path(dir: &DataDir) -> PathBuf {
    dir.root().join(FILE)
}

impl Ledger {
    /// Reads the ledger: a missing file is an empty one, an unreadable one is `None`, so the
    /// caller can stop rather than forget what was tried.
    pub fn load(dir: &DataDir) -> Option<Ledger> {
        load_from(&path(dir))
    }

    /// Writes the ledger. A failed write is logged without names and answers `false`.
    pub fn save(&self, dir: &DataDir) -> bool {
        save_to(&path(dir), self)
    }

    /// Adds the `pulled` sign-ins it does not have yet, as [`Stage::Waiting`], up to
    /// [`MAX_PER_BRIDGE`] per bridge. Only [`Stage::Done`] entries (accounts that are on this
    /// device) leave room: an automatic try that was spent keeps its slot, so a forged feed
    /// cannot trigger more than the cap of sign-ins.
    pub fn merge(&mut self, pulled: &[PulledLogin]) {
        for p in pulled {
            let full = (self.entries.iter())
                .filter(|e| e.bridge == p.bridge)
                .filter(|e| e.stage != Stage::Done)
                .count()
                >= MAX_PER_BRIDGE;
            if !full && !self.has(&p.bridge, &p.account) {
                self.entries.push(Entry {
                    bridge: p.bridge.clone(),
                    account: p.account.clone(),
                    stage: Stage::Waiting,
                });
            }
        }
    }

    fn has(&self, bridge: &str, account: &str) -> bool {
        (self.entries.iter()).any(|e| e.bridge == bridge && e.account == account)
    }

    /// Keeps only the entries `keep` says yes to.
    pub fn retain(&mut self, keep: impl FnMut(&Entry) -> bool) {
        self.entries.retain(keep);
    }

    /// Once per data folder: offers again the [`Stage::Done`] entries `reopen` picks, within
    /// [`MAX_PER_BRIDGE`]. Older versions set `Done` for an account pulled without credentials
    /// (an ADR-0084 shell), so its one automatic sign-in never ran. Answers how many were reopened.
    pub fn reopen_shells(&mut self, reopen: impl Fn(&Entry) -> bool) -> usize {
        if std::mem::replace(&mut self.shells_checked, true) {
            return 0;
        }
        let mut reopened = 0;
        for i in 0..self.entries.len() {
            let bridge = &self.entries[i].bridge;
            let open = (self.entries.iter())
                .filter(|e| &e.bridge == bridge && e.stage != Stage::Done)
                .count();
            if self.entries[i].stage == Stage::Done
                && open < MAX_PER_BRIDGE
                && reopen(&self.entries[i])
            {
                self.entries[i].stage = Stage::Waiting;
                reopened += 1;
            }
        }
        reopened
    }

    /// Sets the stage of one entry.
    pub fn set(&mut self, bridge: &str, account: &str, stage: Stage) {
        for e in &mut self.entries {
            if e.bridge == bridge && e.account == account {
                e.stage = stage;
            }
        }
    }
}

fn load_from(path: &Path) -> Option<Ledger> {
    match std::fs::read(path) {
        Ok(b) => serde_json::from_slice(&b).ok(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(Ledger::default()),
        Err(_) => None,
    }
}

fn save_to(path: &Path, ledger: &Ledger) -> bool {
    let written = serde_json::to_vec(ledger)
        .map_err(std::io::Error::other)
        .and_then(|b| camdeck_config::atomic::write_atomic(path, &b));
    if written.is_err() {
        tracing::warn!("saving the pulled sign-ins list failed");
    }
    written.is_ok()
}

/// Whether `region` is, byte for byte, a host a replayed sign-in of `bridge` may use.
pub fn region_ok(bridge: &str, region: &str) -> bool {
    bridge == "ezviz" && EZVIZ_REGIONS.contains(&region)
}

/// The stored values of one pulled sign-in, by field name. A field the store does not have is
/// left out; any other store fault is returned.
pub fn stored_values(
    store: &dyn SecretStore,
    bridge: &str,
    account: &str,
) -> Result<HashMap<String, SecretString>, SecretError> {
    let mut out = HashMap::new();
    for field in allowed_fields(bridge) {
        match store.get(&login_ref(bridge, account, field)) {
            Ok(v) => {
                out.insert((*field).to_owned(), v);
            }
            Err(SecretError::NotFound) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(out)
}

/// Fills the empty sign-in buffers of `bridge` with the values of the sign-in that was tried
/// and did not finish, so the user only has to press Submit (or fix what the vendor refused).
/// A region outside the fixed list is not filled in, and nothing is while `sync_passwords` is off.
pub fn prefill(
    dir: &DataDir,
    store: &dyn SecretStore,
    buffers: &mut HashMap<String, HashMap<String, String>>,
    bridge: &str,
    sync_passwords: bool,
) {
    if !sync_passwords {
        return;
    }
    let ledger = Ledger::load(dir).unwrap_or_default();
    let Some(e) = (ledger.entries.iter()).find(|e| e.bridge == bridge && e.stage == Stage::Tried)
    else {
        return;
    };
    let Ok(values) = stored_values(store, bridge, &e.account) else {
        return;
    };
    let bufs = buffers.entry(bridge.to_owned()).or_default();
    for (field, value) in values {
        let value = value.expose_secret();
        if field == "region" && !region_ok(bridge, value) {
            continue;
        }
        let buf = bufs.entry(field).or_default();
        if buf.is_empty() {
            value.clone_into(buf);
        }
    }
}

#[cfg(test)]
#[path = "replay_tests.rs"]
mod tests;
