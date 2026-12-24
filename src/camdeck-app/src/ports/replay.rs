//! Sign-ins pulled from another device that this device still has to replay (ADR-0083), kept in
//! `bridge-replay.json` so a restart does not forget them, and the "Sign in" button's prefill.
//!
//! The file holds names only (bridge, account id, state, tries). The values stay in the
//! credential store under `bridge-login/<bridge>/<account>/<field>`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use camdeck_config::paths::DataDir;
use camdeck_core::secret::{SecretError, SecretStore};
use camdeck_core::sync::lock;
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};

use crate::record_sync::bridge_login::{PulledLogin, allowed_fields, login_ref};

const FILE: &str = "bridge-replay.json";

/// Automatic tries of one pulled sign-in. A vendor may lock an account after a few refused
/// sign-ins, so only a passing fault (offline, timeout) is tried again, and at most this often.
pub const MAX_ATTEMPTS: u32 = 3;

/// How long a started sign-in may run before it counts as interrupted (seconds).
const LEASE_SECS: u64 = 600;

/// The wait after the first failed try (seconds); it doubles after each further one.
const BACKOFF_SECS: u64 = 300;

/// Serialises read-change-write of the ledger file between the UI thread and sign-in jobs.
static FILE_LOCK: Mutex<()> = Mutex::new(());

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
    /// A sign-in was started at `at`. When no job of this run holds it, or it ran past its
    /// lease, the app stopped during it: it counts as a failed try that is due at once.
    InProgress,
    /// A try failed for a passing reason; the next one is due at `at`.
    Failed,
    /// The vendor asked for a code (SMS, CAPTCHA): the user finishes it in the dialog.
    NeedsCode,
    /// No automatic try is left: the tries ran out, the values were refused or unusable, or the
    /// bridge was turned off. Written as `tried`, the name older versions use for their one try.
    #[serde(rename = "tried")]
    GaveUp,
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
    /// Tries that failed or were interrupted.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub attempts: u32,
    /// Unix seconds: when an [`Stage::InProgress`] try started, or when a [`Stage::Failed`] one
    /// is due again.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub at: u64,
}

fn is_zero<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}

/// Unix seconds now.
pub fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |d| d.as_secs())
}

impl Entry {
    /// A pulled sign-in not tried yet.
    pub fn new(bridge: &str, account: &str) -> Entry {
        Entry {
            bridge: bridge.to_owned(),
            account: account.to_owned(),
            stage: Stage::Waiting,
            attempts: 0,
            at: 0,
        }
    }

    /// Whether a round may act on this entry at `now`.
    pub fn open(&self, now: u64) -> bool {
        match self.stage {
            Stage::Waiting | Stage::Enabling => true,
            Stage::Failed => self.at <= now,
            Stage::InProgress | Stage::NeedsCode | Stage::GaveUp | Stage::Done => false,
        }
    }

    /// A sign-in starts now.
    pub fn start(&mut self, now: u64) {
        self.stage = Stage::InProgress;
        self.at = now;
    }

    /// One try failed. With `wait` the next one waits [`BACKOFF_SECS`], doubled per earlier
    /// failure; without it (an interrupted try) it is due at once. The last try gives up.
    pub fn fail(&mut self, now: u64, wait: bool) {
        self.attempts = self.attempts.saturating_add(1);
        if self.attempts >= MAX_ATTEMPTS {
            return self.give_up();
        }
        let backoff = BACKOFF_SECS.saturating_mul(1 << (self.attempts - 1).min(16));
        self.stage = Stage::Failed;
        self.at = if wait {
            now.saturating_add(backoff)
        } else {
            now
        };
    }

    /// No automatic try is left.
    pub fn give_up(&mut self) {
        self.stage = Stage::GaveUp;
        self.at = 0;
    }

    /// Whether a started sign-in was interrupted: no job of this run (`running`) holds it, or
    /// it ran past [`LEASE_SECS`].
    pub fn stale(&self, now: u64, running: bool) -> bool {
        self.stage == Stage::InProgress && (!running || now >= self.at.saturating_add(LEASE_SECS))
    }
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

    /// Holds the ledger file for one read-change-write; take it before [`Ledger::load`].
    pub fn lock() -> MutexGuard<'static, ()> {
        lock(&FILE_LOCK)
    }

    /// Changes the entry of `bridge` and `account` on disk with `f`, under [`Ledger::lock`].
    /// Answers the new stage, or `None` when the entry is gone or the file cannot be used.
    pub fn update(
        dir: &DataDir,
        bridge: &str,
        account: &str,
        f: impl FnOnce(&mut Entry),
    ) -> Option<Stage> {
        let _held = Ledger::lock();
        let mut ledger = Ledger::load(dir)?;
        let e = (ledger.entries.iter_mut()).find(|e| e.bridge == bridge && e.account == account)?;
        f(e);
        let stage = e.stage;
        ledger.save(dir).then_some(stage)
    }

    /// Adds the `pulled` sign-ins it does not have yet, as [`Stage::Waiting`]. None is left
    /// out: each account gets its own tries, one bridge at a time, at most [`MAX_ATTEMPTS`].
    pub fn merge(&mut self, pulled: &[PulledLogin]) {
        for p in pulled {
            if !self.has(&p.bridge, &p.account) {
                self.entries.push(Entry::new(&p.bridge, &p.account));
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

    /// Once per data folder: offers again the [`Stage::Done`] entries `reopen` picks. Older
    /// versions set `Done` for an account pulled without credentials (an ADR-0084 shell), so its
    /// automatic sign-in never ran. Answers how many were reopened.
    pub fn reopen_shells(&mut self, reopen: impl Fn(&Entry) -> bool) -> usize {
        if std::mem::replace(&mut self.shells_checked, true) {
            return 0;
        }
        let mut reopened = 0;
        for e in &mut self.entries {
            if e.stage == Stage::Done && reopen(e) {
                *e = Entry::new(&e.bridge, &e.account);
                reopened += 1;
            }
        }
        reopened
    }

    /// Sets the stage of one entry.
    #[cfg(test)]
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

/// Fills the empty sign-in buffers of `bridge` with the values of a sign-in that was tried and
/// did not finish, so the user only has to press Submit (or fix what the vendor refused).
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
    let unfinished = |e: &&Entry| {
        e.bridge == bridge && matches!(e.stage, Stage::Failed | Stage::NeedsCode | Stage::GaveUp)
    };
    let Some(e) = ledger.entries.iter().find(unfinished) else {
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
