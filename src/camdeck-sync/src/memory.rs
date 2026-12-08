//! In-memory [`KeyDirectory`] and [`LocalKeyStore`] for tests of this crate and, with the
//! `test-support` feature, of the crates that use it.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use zeroize::Zeroizing;

use crate::device::{WrappedKeyring, pairing_code};
use crate::keys::{
    ApprovalRequest, DeviceId, DeviceInfo, DirError, KeyDirectory, KeyError, LocalKeyStore,
};
use crate::recovery::RecoveryRecipient;

#[derive(Default)]
struct DirState {
    devices: Vec<DeviceInfo>,
    pending: Vec<ApprovalRequest>,
    wrapped: HashMap<DeviceId, WrappedKeyring>,
    recovery: Option<(RecoveryRecipient, WrappedKeyring)>,
    calls: usize,
    failing: bool,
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

    /// Replace the code a pending request carries, to model a lying directory.
    pub fn forge_pending_code(&self, id: &DeviceId, code: &str) {
        for r in &mut self.raw().pending {
            if &r.device.id == id {
                r.code = code.to_owned();
            }
        }
    }

    fn raw(&self) -> MutexGuard<'_, DirState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn enter(&self) -> Result<MutexGuard<'_, DirState>, DirError> {
        let mut state = self.raw();
        state.calls += 1;
        if state.failing {
            Err(DirError::Network)
        } else {
            Ok(state)
        }
    }
}

impl KeyDirectory for MemoryDirectory {
    fn devices(&self) -> Result<Vec<DeviceInfo>, DirError> {
        Ok(self.enter()?.devices.clone())
    }

    fn add_device(&self, d: DeviceInfo) -> Result<(), DirError> {
        let mut s = self.enter()?;
        s.pending.retain(|r| r.device.id != d.id);
        s.devices.retain(|x| x.id != d.id);
        s.devices.push(d);
        Ok(())
    }

    fn remove_device(&self, id: &DeviceId) -> Result<(), DirError> {
        let mut s = self.enter()?;
        let had = s.devices.len() + s.pending.len() + s.wrapped.len();
        s.devices.retain(|d| &d.id != id);
        s.pending.retain(|r| &r.device.id != id);
        s.wrapped.remove(id);
        if had == s.devices.len() + s.pending.len() + s.wrapped.len() {
            return Err(DirError::NotFound);
        }
        Ok(())
    }

    fn request_approval(&self, d: DeviceInfo) -> Result<(), DirError> {
        let mut s = self.enter()?;
        s.pending.retain(|r| r.device.id != d.id);
        let code = pairing_code(&d.public);
        s.pending.push(ApprovalRequest { device: d, code });
        Ok(())
    }

    fn pending(&self) -> Result<Vec<ApprovalRequest>, DirError> {
        Ok(self.enter()?.pending.clone())
    }

    fn deny(&self, id: &DeviceId) -> Result<(), DirError> {
        let mut s = self.enter()?;
        let before = s.pending.len();
        s.pending.retain(|r| &r.device.id != id);
        if before == s.pending.len() {
            Err(DirError::NotFound)
        } else {
            Ok(())
        }
    }

    fn put_wrapped(&self, to: &DeviceId, w: WrappedKeyring) -> Result<(), DirError> {
        self.enter()?.wrapped.insert(to.clone(), w);
        Ok(())
    }

    fn wrapped_for(&self, id: &DeviceId) -> Result<Option<WrappedKeyring>, DirError> {
        Ok(self.enter()?.wrapped.get(id).cloned())
    }

    fn recovery(&self) -> Result<Option<(RecoveryRecipient, WrappedKeyring)>, DirError> {
        Ok(self.enter()?.recovery.clone())
    }

    fn set_recovery(&self, r: RecoveryRecipient, w: WrappedKeyring) -> Result<(), DirError> {
        self.enter()?.recovery = Some((r, w));
        Ok(())
    }

    fn has_account_key(&self) -> Result<bool, DirError> {
        let s = self.enter()?;
        Ok(!s.wrapped.is_empty() || s.recovery.is_some())
    }
}

#[derive(Default)]
struct StoreState {
    items: HashMap<String, Zeroizing<Vec<u8>>>,
    fail_name: Option<String>,
}

/// A device secret store in memory. `fail_name` makes saves of one name fail with
/// `KeyError::Store`.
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

    fn raw(&self) -> MutexGuard<'_, StoreState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl LocalKeyStore for MemoryKeyStore {
    fn load(&self, name: &str) -> Option<Zeroizing<Vec<u8>>> {
        self.raw().items.get(name).cloned()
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
    fn add_device_clears_its_pending_request_and_replaces_same_id() {
        let dir = MemoryDirectory::new();
        dir.request_approval(info("b")).unwrap();
        assert_eq!(dir.pending().unwrap().len(), 1);
        dir.add_device(info("b")).unwrap();
        dir.add_device(info("b")).unwrap();
        assert!(dir.pending().unwrap().is_empty());
        assert_eq!(dir.devices().unwrap().len(), 1);
    }

    #[test]
    fn remove_device_deletes_its_wrapped_keyring() {
        let dir = MemoryDirectory::new();
        let id = DeviceId("b".into());
        dir.add_device(info("b")).unwrap();
        dir.put_wrapped(&id, WrappedKeyring(vec![1])).unwrap();
        assert!(dir.has_account_key().unwrap());
        dir.remove_device(&id).unwrap();
        assert!(dir.wrapped_for(&id).unwrap().is_none());
        assert!(!dir.has_account_key().unwrap());
        assert_eq!(dir.remove_device(&id).err(), Some(DirError::NotFound));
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
    fn store_saves_loads_deletes_and_can_fail_one_name() {
        let store = MemoryKeyStore::new();
        store.save("a", b"1").unwrap();
        assert_eq!(&store.load("a").unwrap()[..], b"1");
        store.fail_name("a");
        assert_eq!(store.save("a", b"2").err(), Some(KeyError::Store));
        store.save("b", b"3").unwrap();
        store.fail_name("");
        store.delete("a");
        assert!(store.load("a").is_none());
        store.delete("missing");
    }
}
