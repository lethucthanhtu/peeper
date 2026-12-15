//! The app's handle on record sync (ADR-0063): one round split around the UI thread.
//!
//! [`RecordSync::pull`] runs phase one off the UI thread and returns the changes; the app applies
//! them through its normal messages, then calls [`RecordSync::push`] with the config it ended
//! with. The round in between is held here, with the keyring it was opened with, and is dropped
//! when [`RecordSync::cancel`] or [`RecordSync::forget`] runs or the next pull replaces it.
//!
//! A sign-out can land while a phase runs on its worker thread. Each cancel bumps an epoch; a
//! phase that started before it answers [`SyncError::Cancelled`] and leaves no round, push or
//! digest behind, so the next account never finishes the old one's round.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use camdeck_config::model::Config;
use camdeck_core::secret::SecretStore;
use camdeck_sync::Keyring;
use camdeck_sync::records::HlcError;
use camdeck_sync::records::merge::Change;

use super::bridge_login::PulledLogin;
use super::guard::Base;
use super::round::{Pending, RoundError, finish, start};
use super::secret_round::Local;
use super::secret_store::Secrets;
use super::state_file::StateFile;
use crate::cloud::diag::{self, Reason};
use crate::cloud::records::{RecordTransport, TransportError};
use crate::sync_flow::{SyncError, SyncReport};

/// Where the account keyring comes from (the key service on a real build).
pub trait KeyringSource: Send + Sync {
    /// The account keyring, usable on this PC.
    fn keyring(&self) -> Result<Keyring, SyncError>;
}

/// Record sync as the app drives it. Calls block, so the app runs them off the UI thread.
pub trait RecordSync: Send + Sync {
    /// Phase one: stamp local edits in `cfg`, pull and merge. Returns the changes to apply and
    /// the [`Base`] to apply them with, so an item edited meanwhile is left as the user has it.
    fn pull(&self, cfg: &Config) -> Result<(Vec<Change>, Base), SyncError>;
    /// Phase two: `cfg` is the config after the pulled changes were applied. Pushes and saves.
    /// Without a pull before it, answers [`SyncError::Cancelled`].
    fn push(&self, cfg: &Config) -> Result<SyncReport, SyncError>;
    /// Whether what `cfg` syncs, stored passwords and cloud sign-ins included, changed since the
    /// last push. May read the credential store, so call it off the UI thread.
    fn dirty(&self, cfg: &Config) -> bool;
    /// Drops the round in flight. A phase still running answers [`SyncError::Cancelled`].
    fn cancel(&self);
    /// As [`RecordSync::cancel`], and deletes this data folder's sync state.
    fn forget(&self);
    /// Cloud sign-ins pulled this run whose account `cfg` lacks (ADR-0083). None by default.
    fn pending_replays(&self, _cfg: &Config) -> Vec<PulledLogin> {
        Vec::new()
    }
}

/// The record sync of a build without a sync backend.
pub struct NoRecords;

impl RecordSync for NoRecords {
    fn pull(&self, _: &Config) -> Result<(Vec<Change>, Base), SyncError> {
        Err(SyncError::Unavailable)
    }
    fn push(&self, _: &Config) -> Result<SyncReport, SyncError> {
        Err(SyncError::Unavailable)
    }
    fn dirty(&self, _: &Config) -> bool {
        false
    }
    fn cancel(&self) {}
    fn forget(&self) {}
}

/// Milliseconds since the Unix epoch.
type Clock = Box<dyn Fn() -> u64 + Send + Sync>;

fn wall_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

/// A round between [`RecordSync::pull`] and [`RecordSync::push`].
struct InFlight {
    pending: Pending,
    keyring: Keyring,
}

/// [`RecordSync`] over a [`RecordTransport`], the key service and the state file.
pub struct Records {
    transport: Arc<dyn RecordTransport>,
    keys: Arc<dyn KeyringSource>,
    file: StateFile,
    now_ms: Clock,
    round: Mutex<Option<InFlight>>,
    /// True until a round of this app run finished; the first round pulls everything.
    first: AtomicBool,
    /// Digest of the synced items at the last push.
    pushed: Mutex<Option<u64>>,
    /// Bumped by every cancel; a phase that saw an older value is dropped.
    epoch: AtomicU64,
    /// Camera passwords, when this build syncs them (ADR-0081).
    secrets: Option<Secrets>,
}

impl Records {
    /// Record sync over `transport`, sealing with the keyring of `keys`, keeping state in `file`.
    pub fn new(
        transport: Arc<dyn RecordTransport>,
        keys: Arc<dyn KeyringSource>,
        file: StateFile,
    ) -> Records {
        Records::with_clock(transport, keys, file, Box::new(wall_ms))
    }

    /// As [`Records::new`] with a clock in Unix milliseconds (tests).
    pub fn with_clock(
        transport: Arc<dyn RecordTransport>,
        keys: Arc<dyn KeyringSource>,
        file: StateFile,
        now_ms: Clock,
    ) -> Records {
        Records {
            transport,
            keys,
            file,
            now_ms,
            round: Mutex::new(None),
            first: AtomicBool::new(true),
            pushed: Mutex::new(None),
            epoch: AtomicU64::new(0),
            secrets: None,
        }
    }

    /// Also sync the camera passwords of `store` while the user lets them (ADR-0081).
    pub fn with_secrets(mut self, store: Arc<dyn SecretStore>) -> Records {
        self.secrets = Some(Secrets::new(store));
        self
    }

    /// What a round syncs from `cfg`; see [`Secrets::local`].
    fn local<'a>(&self, cfg: &'a Config, fresh: &[String]) -> Local<'a> {
        match &self.secrets {
            Some(s) => s.local(cfg, fresh),
            None => Local::from(cfg),
        }
    }

    fn round(&self) -> MutexGuard<'_, Option<InFlight>> {
        self.round.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn pushed(&self) -> MutexGuard<'_, Option<u64>> {
        self.pushed.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn epoch(&self) -> u64 {
        self.epoch.load(Ordering::Acquire)
    }

    /// [`SyncError::Cancelled`] when a cancel ran since `seen`.
    fn still(&self, seen: u64) -> Result<(), SyncError> {
        if self.epoch() == seen {
            Ok(())
        } else {
            Err(SyncError::Cancelled)
        }
    }
}

/// A digest of what `local` syncs. Payloads only; never stored or sent.
fn digest(local: &Local) -> u64 {
    let mut h = DefaultHasher::new();
    for item in local.items() {
        item.kind.hash(&mut h);
        item.local_id.hash(&mut h);
        item.payload.hash(&mut h);
    }
    h.finish()
}

/// The reason code of a round failure the user can act on (connection or clock).
fn round_reason(e: &RoundError) -> Option<Reason> {
    match e {
        RoundError::Transport(TransportError::Offline) => Some(Reason::Offline),
        RoundError::Transport(TransportError::Limited | TransportError::Server) => {
            Some(Reason::Network)
        }
        RoundError::Clock(HlcError::TooFarAhead) => Some(Reason::ClockSkew),
        _ => None,
    }
}

/// The sentence the UI shows for why a round stopped; logged with a reason code when it has one.
fn sync_error(e: RoundError) -> SyncError {
    let reason = round_reason(&e);
    let error = match e {
        RoundError::Transport(t) => match t {
            TransportError::Offline | TransportError::Limited | TransportError::Server => {
                SyncError::Network
            }
            TransportError::SignIn => SyncError::BadCredentials,
            TransportError::Full => SyncError::StorageFull,
            TransportError::Rejected => SyncError::Refused,
        },
        RoundError::Clock(_) => SyncError::Clock,
        RoundError::Record(_) => SyncError::Refused,
        RoundError::Load(_) | RoundError::Save(_) => SyncError::Disk,
        RoundError::Cancelled => SyncError::Cancelled,
    };
    match reason {
        Some(reason) => diag::fail("round", error, reason),
        None => {
            tracing::warn!(target: "sync", ?error, "round failed");
            error
        }
    }
}

impl RecordSync for Records {
    fn pull(&self, cfg: &Config) -> Result<(Vec<Change>, Base), SyncError> {
        let seen = self.epoch();
        let keyring = self.keys.keyring()?;
        let first = self.first.load(Ordering::Acquire);
        diag::LAST.clear();
        tracing::info!(target: "sync", first, "round start");
        let started = start(
            &*self.transport,
            &keyring,
            &self.file,
            self.local(cfg, &[]),
            (self.now_ms)(),
            first,
            &|| self.epoch() == seen,
        )
        .map_err(sync_error)?;
        let mut round = self.round();
        self.still(seen)?;
        *round = Some(InFlight {
            pending: started.pending,
            keyring,
        });
        Ok((started.changes, started.base))
    }

    fn push(&self, cfg: &Config) -> Result<SyncReport, SyncError> {
        let (
            seen,
            InFlight {
                mut pending,
                keyring,
            },
        ) = {
            let mut round = self.round();
            let Some(taken) = round.take() else {
                return Err(SyncError::Cancelled);
            };
            (self.epoch(), taken)
        };
        let now = (self.now_ms)();
        self.still(seen)?;
        let live = || self.epoch() == seen;
        let (held, base) = pending.take_secrets();
        let passwords =
            (self.secrets.as_ref()).map_or_else(Vec::new, |s| s.apply(cfg, &held, base));
        pending.guard_secrets(&held, &passwords);
        let src = self.local(cfg, &passwords);
        let sent = digest(&src);
        let mut report = finish(
            &*self.transport,
            &keyring,
            &self.file,
            pending,
            src,
            now,
            &live,
        )
        .map_err(sync_error)?;
        self.still(seen)?;
        self.first.store(false, Ordering::Release);
        *self.pushed() = Some(sent);
        report.at = i64::try_from(now / 1000).unwrap_or(0);
        report.passwords = (self.secrets.as_ref()).map_or_else(Vec::new, Secrets::take_stored);
        let r = &report;
        tracing::info!(target: "sync", pulled = r.pulled, pushed = r.pushed, conflicts = r.conflicts,
            unreadable = r.unreadable, too_large = r.too_large, "round ok");
        Ok(report)
    }

    fn dirty(&self, cfg: &Config) -> bool {
        *self.pushed() != Some(digest(&self.local(cfg, &[])))
    }

    fn cancel(&self) {
        let mut round = self.round();
        self.epoch.fetch_add(1, Ordering::AcqRel);
        round.take();
    }

    fn forget(&self) {
        self.cancel();
        *self.pushed() = None;
        self.first.store(true, Ordering::Release);
        if let Err(e) = self.file.delete() {
            tracing::warn!("sync state cleanup failed: {}", e.kind());
        }
    }

    fn pending_replays(&self, cfg: &Config) -> Vec<PulledLogin> {
        (self.secrets.as_ref()).map_or_else(Vec::new, |s| s.pending_replays(cfg))
    }
}

#[cfg(test)]
#[path = "runner_tests.rs"]
mod tests;
