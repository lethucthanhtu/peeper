//! The end-to-end key effects (ADR-0051, ADR-0077): each runs off the UI thread and answers with
//! one message. Nothing here reads or logs a key or a recovery code.

use std::sync::{Mutex, PoisonError, mpsc};

use super::Runtime;
use super::runtime::Notifier;
use crate::state::{AppState, Msg};
use crate::sync_flow::{Account, KeyAction, ModeRead};

/// Opens or makes the keys. A new account starts in the mode picked on the sign-in form, Strict
/// when none was recorded. Easy: a code the server now holds is not shown (ADR-0077).
pub(super) fn prepare(rt: &Runtime, n: Notifier, account: Account, state: &AppState) {
    let first = crate::sync_flow::first_mode(state.settings.sync_choice.as_ref());
    let keys = rt.sync_keys.clone();
    rt.handle.spawn_blocking(move || {
        let outcome = keys.prepare_first(&account, first);
        let outcome = crate::sync_flow::skip_saved_step(outcome, keys.escrow_status());
        n.send(Msg::SyncKeysReady(outcome));
    });
}

/// The one read of the account's recovery mode. The answer carries `epoch` back, so the state
/// can tell it from a read that began before a sign-out.
pub(super) fn read_mode(rt: &Runtime, n: Notifier, epoch: u64) {
    let keys = rt.sync_keys.clone();
    rt.handle.spawn_blocking(move || {
        let read = keys.mode().map(|mode| ModeRead {
            mode,
            escrow: keys.escrow_status(),
        });
        n.send(Msg::SyncModeReady(epoch, read));
    });
}

/// The device lists and the pending requests.
pub(super) fn view(rt: &Runtime, n: Notifier, account: Account) {
    let keys = rt.sync_keys.clone();
    rt.handle.spawn_blocking(move || {
        // What the user last saw; the first list after sign-in is compared to it.
        if let Some(ids) = keys.devices_seen(&account) {
            n.send(Msg::SyncDevicesSeen(account.clone(), ids));
        }
        n.send(Msg::SyncKeyView(keys.view(&account)));
    });
}

/// One key action: approve, recover, switch the mode and so on.
pub(super) fn act(rt: &Runtime, n: Notifier, account: Account, action: KeyAction) {
    let keys = rt.sync_keys.clone();
    rt.handle.spawn_blocking(move || {
        let done = keys.act(&account, &action);
        let done = crate::sync_flow::skip_saved_step_done(&action, done, keys.escrow_status());
        n.send(Msg::SyncKeyDone(done));
    });
}

/// Signs out, then deletes what this PC keeps for the account: everything with `forget_data`,
/// else the session only. In line with the other local writes, see [`in_order`].
pub(super) fn sign_out(rt: &Runtime, forget_data: bool) {
    let service = rt.sync.clone();
    let keys = rt.sync_keys.clone();
    in_order(rt, move || {
        service.sign_out();
        if forget_data {
            keys.forget_all_local();
        } else {
            keys.forget_local();
        }
    });
}

/// Deletes everything this PC keeps for sync (local only).
pub(super) fn forget_all(rt: &Runtime) {
    let keys = rt.sync_keys.clone();
    in_order(rt, move || keys.forget_all_local());
}

/// Saves the device ids the user has seen (local only).
pub(super) fn save_devices(rt: &Runtime, account: Account, ids: Vec<String>) {
    let keys = rt.sync_keys.clone();
    in_order(rt, move || keys.save_devices_seen(&account, &ids));
}

/// Runs the local writes one at a time, in the order they were asked for: a save asked before a
/// forget-all can then never run after it and bring the list back. Each write is an ordinary
/// blocking task that first waits for the one asked before it (which ended, panicked or was
/// dropped), so closing the runtime still waits for the writes like any other blocking task.
fn in_order(rt: &Runtime, write: impl FnOnce() + Send + 'static) {
    static LAST: Mutex<Option<mpsc::Receiver<()>>> = Mutex::new(None);
    let (done, next) = mpsc::channel::<()>();
    let before = LAST
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .replace(next);
    rt.handle.spawn_blocking(move || {
        let _done = done; // dropped when this write ends, however it ends
        if let Some(before) = before {
            let _ = before.recv(); // an error is the answer: the write before has ended
        }
        write();
    });
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use camdeck_config::model::{Config, Layout};
    use camdeck_config::paths::DataDir;
    use camdeck_config::store::ConfigStore;
    use camdeck_core::secret::{InMemorySecretStore, SecretStore};
    use camdeck_lan::provider::LanProvider;

    use super::*;
    use crate::state::Effect;
    use crate::sync_escrow::{EscrowMode, EscrowStatus};
    use crate::sync_flow::{KeyDone, KeyOutcome, KeyView, RecoveryText, SyncError, SyncKeys};

    /// Keys that answer fixed values and record what the effects ask of them.
    struct SpyKeys {
        saved: Mutex<Vec<Vec<String>>>,
        first: Mutex<Vec<EscrowMode>>,
        /// The local writes, in the order they ran.
        writes: Mutex<Vec<&'static str>>,
    }

    impl SyncKeys for SpyKeys {
        fn prepare(&self, _: &Account) -> Result<KeyOutcome, SyncError> {
            Ok(KeyOutcome::Ready)
        }
        fn prepare_first(&self, _: &Account, first: EscrowMode) -> Result<KeyOutcome, SyncError> {
            self.first.lock().unwrap().push(first);
            Ok(KeyOutcome::Ready)
        }
        fn view(&self, _: &Account) -> Result<KeyView, SyncError> {
            Ok(KeyView::default())
        }
        fn devices_seen(&self, _: &Account) -> Option<Vec<String>> {
            Some(vec!["old".into()])
        }
        fn save_devices_seen(&self, _: &Account, ids: &[String]) {
            // Slow on purpose: a forget-all queued after it must still run after it.
            std::thread::sleep(Duration::from_millis(100));
            self.saved.lock().unwrap().push(ids.to_vec());
            self.writes.lock().unwrap().push("save");
        }
        fn act(&self, _: &Account, _: &KeyAction) -> Result<KeyDone, SyncError> {
            Ok(KeyDone::NewRecovery(RecoveryText::new("code".into())))
        }
        fn forget_local(&self) {}
        fn mode(&self) -> Result<EscrowMode, SyncError> {
            Ok(EscrowMode::Easy)
        }
        fn escrow_status(&self) -> EscrowStatus {
            EscrowStatus::Stored
        }
        fn forget_all_local(&self) {
            self.writes.lock().unwrap().push("forget all");
        }
    }

    fn account() -> Account {
        Account {
            email: "a@b.c".into(),
        }
    }

    struct Fixture {
        _home: tempfile::TempDir,
        tokio: tokio::runtime::Runtime,
        rt: Runtime,
        state: AppState,
        keys: Arc<SpyKeys>,
    }

    fn fixture() -> Fixture {
        let home = tempfile::tempdir().unwrap();
        let dir = DataDir::resolve(
            Some(home.path().join("data").into()),
            Path::new("E:\\unused"),
        );
        let tokio = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let store: Arc<dyn SecretStore> = Arc::new(InMemorySecretStore::new());
        let lan = Arc::new(LanProvider::new(store.clone(), None));
        let state = AppState::new(&dir, &Config::default(), Layout::default());
        let mut rt = Runtime::new(
            tokio.handle().clone(),
            Arc::new(ConfigStore::new(dir)),
            store,
            lan,
            home.path().join("bridges"),
        );
        let keys = Arc::new(SpyKeys {
            saved: Mutex::new(Vec::new()),
            first: Mutex::new(Vec::new()),
            writes: Mutex::new(Vec::new()),
        });
        rt.sync_keys = keys.clone();
        Fixture {
            _home: home,
            tokio,
            rt,
            state,
            keys,
        }
    }

    /// The first `count` messages from background work.
    fn msgs(f: &Fixture, count: usize) -> Vec<Msg> {
        let _ = &f.tokio;
        let mut got = Vec::new();
        camdeck_core::test_support::wait_until(
            "no message",
            Duration::from_secs(10),
            Duration::from_millis(5),
            || {
                got.extend(f.rt.drain_msgs());
                got.len() >= count
            },
        );
        got
    }

    #[test]
    fn a_list_fetch_sends_the_saved_ids_before_the_list() {
        let mut f = fixture();
        super::super::apply(Effect::SyncKeyView(account()), &f.state, &mut f.rt);
        let got = msgs(&f, 2);
        assert!(
            matches!(&got[0], Msg::SyncDevicesSeen(a, ids) if *a == account() && ids == &["old"]),
            "the saved ids come first: {:?}",
            got[0]
        );
        assert!(matches!(&got[1], Msg::SyncKeyView(Ok(_))), "{:?}", got[1]);
    }

    #[test]
    fn removing_a_device_with_the_code_stored_shows_no_code() {
        let mut f = fixture();
        let effect = Effect::SyncKeyAction(account(), KeyAction::Remove("x".into()));
        super::super::apply(effect, &f.state, &mut f.rt);
        let got = msgs(&f, 1);
        assert!(
            matches!(&got[0], Msg::SyncKeyDone(Ok(KeyDone::Rotated))),
            "{:?}",
            got[0]
        );
    }

    #[test]
    fn the_save_effect_reaches_the_keys() {
        let mut f = fixture();
        let ids = vec!["me".to_owned(), "b".to_owned()];
        let effect = Effect::SyncDevicesSave(account(), ids.clone());
        super::super::apply(effect, &f.state, &mut f.rt);
        camdeck_core::test_support::wait_until(
            "not saved",
            Duration::from_secs(10),
            Duration::from_millis(5),
            || !f.keys.saved.lock().unwrap().is_empty(),
        );
        assert_eq!(*f.keys.saved.lock().unwrap(), vec![ids]);
    }

    #[test]
    fn the_key_step_passes_the_recorded_choice_and_strict_without_one() {
        let mut f = fixture();
        super::super::apply(Effect::SyncKeys(account()), &f.state, &mut f.rt);
        assert!(matches!(&msgs(&f, 1)[0], Msg::SyncKeysReady(Ok(_))));
        let at = time::OffsetDateTime::now_utc();
        f.state.settings.sync_choice = Some(crate::sync_flow::mode_choice(EscrowMode::Easy, at));
        super::super::apply(Effect::SyncKeys(account()), &f.state, &mut f.rt);
        msgs(&f, 1);
        assert_eq!(
            *f.keys.first.lock().unwrap(),
            vec![EscrowMode::Strict, EscrowMode::Easy],
            "no record: Strict; then the picked mode"
        );
    }

    #[test]
    fn a_save_queued_before_forget_all_never_runs_after_it() {
        let mut f = fixture();
        let save = Effect::SyncDevicesSave(account(), vec!["me".to_owned()]);
        super::super::apply(save, &f.state, &mut f.rt);
        super::super::apply(Effect::SyncForgetLocal, &f.state, &mut f.rt);
        camdeck_core::test_support::wait_until(
            "the writes did not run",
            Duration::from_secs(10),
            Duration::from_millis(5),
            || f.keys.writes.lock().unwrap().len() == 2,
        );
        assert_eq!(*f.keys.writes.lock().unwrap(), vec!["save", "forget all"]);
    }

    #[test]
    fn writes_still_queued_at_quit_run_before_the_runtime_is_gone() {
        let mut f = fixture();
        let save = Effect::SyncDevicesSave(account(), vec!["me".to_owned()]);
        super::super::apply(save, &f.state, &mut f.rt);
        super::super::apply(Effect::SyncForgetLocal, &f.state, &mut f.rt);
        let keys = f.keys.clone();
        drop(f);
        assert_eq!(*keys.writes.lock().unwrap(), vec!["save", "forget all"]);
    }
}
