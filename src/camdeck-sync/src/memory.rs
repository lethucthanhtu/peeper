//! In-memory [`KeyDirectory`] and [`LocalKeyStore`] for tests of this crate and, with the
//! `test-support` feature, of the crates that use it.
//!
//! The directory enforces the backend contract of [`KeyDirectory`]: compare-and-swap on the
//! epoch, pairing requests that expire after [`PAIRING_TTL_SECS`], single-use `respond` and
//! `reveal`, and at most [`PAIRING_REQUESTS_PER_HOUR`] requests per rolling hour. Time is a
//! virtual clock moved by [`MemoryDirectory::advance_clock`].

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use zeroize::Zeroizing;

use crate::device::WrappedKeyring;
use crate::keys::{
    ApprovalRequest, Commit, DeviceId, DeviceInfo, DirError, KeyDirectory, KeyError, LocalKeyStore,
    PairResponse,
};
use crate::recovery::RecoveryRecipient;

/// How long a pairing request lives.
pub const PAIRING_TTL_SECS: u64 = 600;
/// How many pairing requests an account may make per rolling hour.
pub const PAIRING_REQUESTS_PER_HOUR: usize = 10;

#[derive(Default)]
struct DirState {
    epoch: u64,
    devices: Vec<DeviceInfo>,
    pending: Vec<(u64, ApprovalRequest)>,
    wrapped: HashMap<DeviceId, WrappedKeyring>,
    recovery: Option<(RecoveryRecipient, WrappedKeyring)>,
    requests: Vec<u64>,
    now: u64,
    calls: usize,
    failing: bool,
    bump_next: bool,
    lose_reply: bool,
}

impl DirState {
    fn expire(&mut self) {
        let now = self.now;
        self.pending
            .retain(|(created, _)| now.saturating_sub(*created) < PAIRING_TTL_SECS);
        self.requests.retain(|t| now.saturating_sub(*t) < 3600);
    }

    fn request(&mut self, id: &DeviceId) -> Result<&mut ApprovalRequest, DirError> {
        self.pending
            .iter_mut()
            .map(|(_, r)| r)
            .find(|r| &r.device.id == id)
            .ok_or(DirError::NotFound)
    }
}

/// A key directory in memory. Counts calls and can be told to fail with `DirError::Network`.
#[derive(Default)]
pub struct MemoryDirectory {
    state: Mutex<DirState>,
}

impl MemoryDirectory {
    /// An empty directory.
    pub fn new() -> MemoryDirectory {
        MemoryDirectory::default()
    }

    /// While `true`, every [`KeyDirectory`] call fails with `Network` (and still counts).
    pub fn set_failing(&self, failing: bool) {
        self.raw().failing = failing;
    }

    /// How many [`KeyDirectory`] calls were made so far.
    pub fn calls(&self) -> usize {
        self.raw().calls
    }

    /// Move the virtual clock forward.
    pub fn advance_clock(&self, secs: u64) {
        let mut s = self.raw();
        s.now = s.now.saturating_add(secs);
    }

    /// Model another writer: the next `commit` finds the epoch already moved on.
    pub fn bump_epoch_before_next_commit(&self) {
        self.raw().bump_next = true;
    }

    /// Model a lost reply: the next successful `commit` is applied but answers `Network`.
    pub fn lose_next_commit_reply(&self) {
        self.raw().lose_reply = true;
    }

    /// Store a wrap without any check, to model a lying or replaying directory.
    pub fn put_wrapped_raw(&self, id: &DeviceId, w: WrappedKeyring) {
        self.raw().wrapped.insert(id.clone(), w);
    }

    /// Replace the recovery recipient and wrap without any check.
    pub fn set_recovery_raw(&self, r: RecoveryRecipient, w: WrappedKeyring) {
        self.raw().recovery = Some((r, w));
    }

    /// Change a pending request in place, to model a lying directory.
    pub fn tamper_pending(&self, id: &DeviceId, f: impl FnOnce(&mut ApprovalRequest)) {
        if let Some((_, r)) = self
            .raw()
            .pending
            .iter_mut()
            .find(|(_, r)| &r.device.id == id)
        {
            f(r);
        }
    }

    fn raw(&self) -> MutexGuard<'_, DirState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn enter(&self) -> Result<MutexGuard<'_, DirState>, DirError> {
        let mut state = self.raw();
        state.calls += 1;
        if state.failing {
            return Err(DirError::Network);
        }
        state.expire();
        Ok(state)
    }
}

impl KeyDirectory for MemoryDirectory {
    fn epoch(&self) -> Result<u64, DirError> {
        Ok(self.enter()?.epoch)
    }

    fn devices(&self) -> Result<Vec<DeviceInfo>, DirError> {
        Ok(self.enter()?.devices.clone())
    }

    fn wrapped_for(&self, id: &DeviceId) -> Result<Option<WrappedKeyring>, DirError> {
        Ok(self.enter()?.wrapped.get(id).cloned())
    }

    fn recovery(&self) -> Result<Option<(RecoveryRecipient, WrappedKeyring)>, DirError> {
        Ok(self.enter()?.recovery.clone())
    }

    fn has_account_key(&self) -> Result<bool, DirError> {
        let s = self.enter()?;
        Ok(!s.wrapped.is_empty() || s.recovery.is_some())
    }

    fn commit(&self, expected: u64, c: Commit) -> Result<u64, DirError> {
        let mut s = self.enter()?;
        if std::mem::take(&mut s.bump_next) {
            s.epoch += 1;
        }
        if s.epoch != expected {
            return Err(DirError::Conflict);
        }
        if let Some(id) = &c.remove
            && !s.devices.iter().any(|d| &d.id == id)
        {
            return Err(DirError::NotFound);
        }
        // A wrap must belong to a device that is listed once this commit applies (the backend
        // has a foreign key from wraps to devices). Checked before anything changes.
        let listed = |id: &DeviceId| {
            c.add.as_ref().is_some_and(|d| &d.id == id)
                || (c.remove.as_ref() != Some(id) && s.devices.iter().any(|d| &d.id == id))
        };
        if !c.wraps.iter().all(|(id, _)| listed(id)) {
            return Err(DirError::NotFound);
        }
        if let Some(id) = &c.remove {
            s.devices.retain(|d| &d.id != id);
            s.pending.retain(|(_, r)| &r.device.id != id);
            s.wrapped.remove(id);
        }
        if let Some(d) = c.add {
            s.pending.retain(|(_, r)| r.device.id != d.id);
            s.devices.retain(|x| x.id != d.id);
            s.devices.push(d);
        }
        for (id, w) in c.wraps {
            s.wrapped.insert(id, w);
        }
        if let Some(r) = c.recovery {
            s.recovery = Some(r);
        }
        s.epoch += 1;
        if std::mem::take(&mut s.lose_reply) {
            return Err(DirError::Network);
        }
        Ok(s.epoch)
    }

    fn request_approval(&self, d: DeviceInfo, commit: [u8; 32]) -> Result<(), DirError> {
        let mut s = self.enter()?;
        if s.requests.len() >= PAIRING_REQUESTS_PER_HOUR {
            return Err(DirError::Limited);
        }
        let now = s.now;
        s.requests.push(now);
        s.pending.retain(|(_, r)| r.device.id != d.id);
        s.pending.push((
            now,
            ApprovalRequest {
                device: d,
                commit,
                response: None,
                reveal: None,
            },
        ));
        Ok(())
    }

    fn pending(&self) -> Result<Vec<ApprovalRequest>, DirError> {
        Ok(self
            .enter()?
            .pending
            .iter()
            .map(|(_, r)| r.clone())
            .collect())
    }

    fn respond(&self, id: &DeviceId, r: PairResponse) -> Result<(), DirError> {
        let mut s = self.enter()?;
        let request = s.request(id)?;
        if request.response.is_some() {
            return Err(DirError::Conflict);
        }
        request.response = Some(r);
        Ok(())
    }

    fn reveal(&self, id: &DeviceId, nonce: [u8; 16]) -> Result<(), DirError> {
        let mut s = self.enter()?;
        let request = s.request(id)?;
        if request.response.is_none() || request.reveal.is_some() {
            return Err(DirError::Conflict);
        }
        request.reveal = Some(nonce);
        Ok(())
    }

    fn deny(&self, id: &DeviceId) -> Result<(), DirError> {
        let mut s = self.enter()?;
        s.request(id)?;
        s.pending.retain(|(_, r)| &r.device.id != id);
        Ok(())
    }
}

#[derive(Default)]
struct StoreState {
    items: HashMap<String, Zeroizing<Vec<u8>>>,
    fail_name: Option<String>,
    fail_load: bool,
}

/// A device secret store in memory. `fail_name` makes saves of one name fail with
/// `KeyError::Store`; `fail_load` makes every load fail.
#[derive(Default)]
pub struct MemoryKeyStore {
    state: Mutex<StoreState>,
}

impl MemoryKeyStore {
    /// An empty store.
    pub fn new() -> MemoryKeyStore {
        MemoryKeyStore::default()
    }

    /// Make `save` of `name` fail; an empty name turns the failure off.
    pub fn fail_name(&self, name: &str) {
        self.raw().fail_name = if name.is_empty() {
            None
        } else {
            Some(name.to_owned())
        };
    }

    /// While `true`, every `load` fails with `KeyError::Store`.
    pub fn fail_load(&self, failing: bool) {
        self.raw().fail_load = failing;
    }

    fn raw(&self) -> MutexGuard<'_, StoreState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl LocalKeyStore for MemoryKeyStore {
    fn load(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, KeyError> {
        let s = self.raw();
        if s.fail_load {
            return Err(KeyError::Store);
        }
        Ok(s.items.get(name).cloned())
    }

    fn save(&self, name: &str, bytes: &[u8]) -> Result<(), KeyError> {
        let mut s = self.raw();
        if s.fail_name.as_deref() == Some(name) {
            return Err(KeyError::Store);
        }
        s.items
            .insert(name.to_owned(), Zeroizing::new(bytes.to_vec()));
        Ok(())
    }

    fn delete(&self, name: &str) {
        self.raw().items.remove(name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::DeviceSecret;

    fn info(id: &str) -> DeviceInfo {
        DeviceInfo {
            id: DeviceId(id.into()),
            name: id.into(),
            public: DeviceSecret::generate().unwrap().public(),
        }
    }

    fn response() -> PairResponse {
        PairResponse {
            approver: DeviceId("a".into()),
            public: DeviceSecret::generate().unwrap().public(),
            nonce: [7; 16],
        }
    }

    #[test]
    fn directory_counts_calls_and_fails_on_demand() {
        let dir = MemoryDirectory::new();
        dir.devices().unwrap();
        dir.pending().unwrap();
        assert_eq!(dir.calls(), 2);
        dir.set_failing(true);
        assert_eq!(dir.devices().err(), Some(DirError::Network));
        assert_eq!(dir.calls(), 3);
    }

    #[test]
    fn commit_is_compare_and_swap_on_the_epoch() {
        let dir = MemoryDirectory::new();
        let add = Commit {
            add: Some(info("a")),
            ..Commit::default()
        };
        assert_eq!(dir.commit(1, add.clone()).err(), Some(DirError::Conflict));
        assert!(dir.devices().unwrap().is_empty());
        assert_eq!(dir.commit(0, add.clone()).unwrap(), 1);
        assert_eq!(dir.commit(0, add.clone()).err(), Some(DirError::Conflict));
        dir.bump_epoch_before_next_commit();
        assert_eq!(dir.commit(1, add).err(), Some(DirError::Conflict));
        assert_eq!(dir.epoch().unwrap(), 2);
    }

    #[test]
    fn commit_add_clears_pending_and_remove_deletes_wrap_or_is_not_found() {
        let dir = MemoryDirectory::new();
        let b = DeviceId("b".into());
        dir.request_approval(info("b"), [0; 32]).unwrap();
        let add = Commit {
            add: Some(info("b")),
            wraps: vec![(b.clone(), WrappedKeyring(vec![1]))],
            ..Commit::default()
        };
        dir.commit(0, add.clone()).unwrap();
        dir.commit(1, add).unwrap();
        assert!(dir.pending().unwrap().is_empty());
        assert_eq!(dir.devices().unwrap().len(), 1);
        assert!(dir.has_account_key().unwrap());
        let remove = Commit {
            remove: Some(b.clone()),
            ..Commit::default()
        };
        dir.commit(2, remove.clone()).unwrap();
        assert!(dir.wrapped_for(&b).unwrap().is_none());
        assert!(!dir.has_account_key().unwrap());
        assert_eq!(dir.commit(3, remove).err(), Some(DirError::NotFound));
        assert_eq!(dir.epoch().unwrap(), 3);
    }

    #[test]
    fn a_wrap_for_a_device_that_is_not_listed_is_refused_and_changes_nothing() {
        let dir = MemoryDirectory::new();
        let (a, b) = (DeviceId("a".into()), DeviceId("b".into()));
        let wrap = |id: &DeviceId| (id.clone(), WrappedKeyring(vec![1]));
        let stray = Commit {
            add: Some(info("a")),
            wraps: vec![wrap(&a), wrap(&b)],
            ..Commit::default()
        };
        assert_eq!(dir.commit(0, stray).err(), Some(DirError::NotFound));
        assert!(dir.devices().unwrap().is_empty());
        assert_eq!(dir.epoch().unwrap(), 0);
        let add_a = Commit {
            add: Some(info("a")),
            wraps: vec![wrap(&a)],
            ..Commit::default()
        };
        dir.commit(0, add_a).unwrap();
        // The device being removed cannot get a wrap in the same commit.
        let add_b = Commit {
            add: Some(info("b")),
            ..Commit::default()
        };
        dir.commit(1, add_b).unwrap();
        let remove_and_wrap = Commit {
            remove: Some(b.clone()),
            wraps: vec![wrap(&a), wrap(&b)],
            ..Commit::default()
        };
        assert_eq!(
            dir.commit(2, remove_and_wrap).err(),
            Some(DirError::NotFound)
        );
        assert_eq!(dir.devices().unwrap().len(), 2);
    }

    #[test]
    fn pairing_requests_expire_after_the_ttl() {
        let dir = MemoryDirectory::new();
        let b = DeviceId("b".into());
        dir.request_approval(info("b"), [0; 32]).unwrap();
        dir.advance_clock(PAIRING_TTL_SECS - 1);
        assert_eq!(dir.pending().unwrap().len(), 1);
        dir.advance_clock(1);
        assert!(dir.pending().unwrap().is_empty());
        assert_eq!(dir.respond(&b, response()).err(), Some(DirError::NotFound));
        assert_eq!(dir.reveal(&b, [1; 16]).err(), Some(DirError::NotFound));
        assert_eq!(dir.deny(&b).err(), Some(DirError::NotFound));
    }

    #[test]
    fn respond_and_reveal_are_single_use_and_ordered() {
        let dir = MemoryDirectory::new();
        let b = DeviceId("b".into());
        dir.request_approval(info("b"), [0; 32]).unwrap();
        assert_eq!(dir.reveal(&b, [1; 16]).err(), Some(DirError::Conflict));
        dir.respond(&b, response()).unwrap();
        assert_eq!(dir.respond(&b, response()).err(), Some(DirError::Conflict));
        dir.reveal(&b, [1; 16]).unwrap();
        assert_eq!(dir.reveal(&b, [2; 16]).err(), Some(DirError::Conflict));
        assert_eq!(dir.pending().unwrap()[0].reveal, Some([1; 16]));
    }

    #[test]
    fn pairing_requests_are_rate_limited_per_hour() {
        let dir = MemoryDirectory::new();
        for _ in 0..PAIRING_REQUESTS_PER_HOUR {
            dir.request_approval(info("b"), [0; 32]).unwrap();
        }
        assert_eq!(
            dir.request_approval(info("b"), [0; 32]).err(),
            Some(DirError::Limited)
        );
        dir.advance_clock(3600);
        dir.request_approval(info("b"), [0; 32]).unwrap();
    }

    #[test]
    fn deny_unknown_is_not_found() {
        let dir = MemoryDirectory::new();
        assert_eq!(
            dir.deny(&DeviceId("x".into())).err(),
            Some(DirError::NotFound)
        );
    }

    #[test]
    fn store_saves_loads_deletes_and_can_fail() {
        let store = MemoryKeyStore::new();
        store.save("a", b"1").unwrap();
        assert_eq!(&store.load("a").unwrap().unwrap()[..], b"1");
        store.fail_name("a");
        assert_eq!(store.save("a", b"2").err(), Some(KeyError::Store));
        store.save("b", b"3").unwrap();
        store.fail_name("");
        store.delete("a");
        assert!(store.load("a").unwrap().is_none());
        store.delete("missing");
        store.fail_load(true);
        assert_eq!(store.load("b").err(), Some(KeyError::Store));
    }
}
