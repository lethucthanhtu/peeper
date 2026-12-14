//! A sign-out that lands while a key action is starting.

use std::sync::Weak;

use camdeck_sync::keys::DirError;

use super::*;

/// A key store that runs a hook once, on the next read of this device's id.
struct HookStore {
    inner: MemoryKeyStore,
    hook: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl LocalKeyStore for HookStore {
    fn load(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, KeyError> {
        if name == DEVICE_ID_NAME {
            let hook = self.hook.lock().unwrap().take();
            if let Some(hook) = hook {
                hook();
            }
        }
        self.inner.load(name)
    }
    fn save(&self, name: &str, bytes: &[u8]) -> Result<(), KeyError> {
        self.inner.save(name, bytes)
    }
    fn delete(&self, name: &str) {
        self.inner.delete(name);
    }
}

/// An escrow table that accepts every call and holds no row.
struct NoRow;

impl EscrowDirectory for NoRow {
    fn put_escrow(&self, _: &[u8], _: u64) -> Result<(), DirError> {
        Ok(())
    }
    fn read_escrow(&self) -> Result<Option<(Vec<u8>, u64)>, DirError> {
        Ok(None)
    }
    fn delete_escrow(&self) -> Result<(), DirError> {
        Ok(())
    }
    fn sign_out_other_sessions(&self) -> Result<(), DirError> {
        Ok(())
    }
}

#[test]
fn an_action_uses_the_session_it_started_in() {
    let dir = Arc::new(MemoryDirectory::new());
    let store = Arc::new(HookStore {
        inner: MemoryKeyStore::new(),
        hook: Mutex::new(None),
    });
    let keys = Arc::new(
        DirectoryKeys::new(dir, store.clone(), "desk".into(), KdfParams::FLOOR)
            .with_escrow(Arc::new(NoRow)),
    );
    keys.prepare_first(&account(), EscrowMode::Easy).unwrap();
    assert!(!keys.secret_sync_allowed(&account()));

    // The sign-out lands right after the action has started.
    let weak: Weak<DirectoryKeys> = Arc::downgrade(&keys);
    *store.hook.lock().unwrap() = Some(Box::new(move || {
        if let Some(keys) = weak.upgrade() {
            keys.end_session();
        }
    }));
    let done = keys.act(&account(), &KeyAction::SetMode(EscrowMode::Strict));
    assert!(matches!(done, Ok(KeyDone::ModeSet { .. })), "{done:?}");
    assert!(
        !keys.secret_sync_allowed(&account()),
        "a switch that began before the sign-out must not mark the next session Strict"
    );
}
