//! Escrow flows over `camdeck-sync`'s in-memory directory and a fake escrow table. Fake
//! credentials only; the tests compare codes without printing them.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use camdeck_sync::device::WrappedKeyring;
use camdeck_sync::keys::{
    ApprovalRequest, Commit, DeviceId, DeviceInfo, DirError, KeyDirectory, PairResponse,
};
use camdeck_sync::memory::{MemoryDirectory, MemoryKeyStore};
use camdeck_sync::{KdfParams, RecoveryCode, RecoveryRecipient};

use super::*;
use crate::record_sync::runner::KeyringSource;
use crate::sync_flow::{
    Account, KeyAction, KeyDone, KeyOutcome, RecoveryText, SyncError, SyncKeys,
};
use crate::sync_keys::{DirectoryKeys, ModeError};

/// The escrow table of one account, with call counters and failure switches.
#[derive(Default)]
struct FakeEscrow {
    row: Mutex<Option<(Vec<u8>, u64)>>,
    reads: AtomicUsize,
    puts: AtomicUsize,
    fail_read: AtomicBool,
    fail_put: AtomicBool,
    fail_delete: AtomicBool,
    fail_revoke: AtomicBool,
    revokes: AtomicUsize,
    /// Clear the row right after the read with this number (1-based; 0 = never).
    clear_after_read: AtomicUsize,
    /// What happened, in order: `revoke`, `put` here and `rotate` in the key directory.
    log: Log,
}

type Log = Arc<Mutex<Vec<&'static str>>>;

impl FakeEscrow {
    fn with_log(log: Log) -> FakeEscrow {
        FakeEscrow {
            log,
            ..FakeEscrow::default()
        }
    }
    fn revokes(&self) -> usize {
        self.revokes.load(Ordering::SeqCst)
    }
    fn clear_after(&self, read: usize) {
        self.clear_after_read.store(read, Ordering::SeqCst);
    }
    fn row(&self) -> Option<(Vec<u8>, u64)> {
        self.row.lock().unwrap().clone()
    }
    fn set_row(&self, data: &[u8], generation: u64) {
        *self.row.lock().unwrap() = Some((data.to_vec(), generation));
    }
    fn reads(&self) -> usize {
        self.reads.load(Ordering::SeqCst)
    }
    fn puts(&self) -> usize {
        self.puts.load(Ordering::SeqCst)
    }
    fn fail(flag: &AtomicBool, on: bool) {
        flag.store(on, Ordering::SeqCst);
    }
    fn holds(&self, code: &RecoveryText, generation: u64) -> bool {
        self.row()
            .is_some_and(|(data, g)| data == code.reveal().as_bytes() && g == generation)
    }
}

impl EscrowDirectory for FakeEscrow {
    fn put_escrow(&self, data: &[u8], generation: u64) -> Result<(), DirError> {
        self.puts.fetch_add(1, Ordering::SeqCst);
        self.log.lock().unwrap().push("put");
        if self.fail_put.load(Ordering::SeqCst) {
            return Err(DirError::Network);
        }
        self.set_row(data, generation);
        Ok(())
    }
    fn read_escrow(&self) -> Result<Option<(Vec<u8>, u64)>, DirError> {
        let n = self.reads.fetch_add(1, Ordering::SeqCst) + 1;
        if self.fail_read.load(Ordering::SeqCst) {
            return Err(DirError::Limited);
        }
        let row = self.row();
        if self.clear_after_read.load(Ordering::SeqCst) == n {
            *self.row.lock().unwrap() = None;
        }
        Ok(row)
    }
    fn delete_escrow(&self) -> Result<(), DirError> {
        if self.fail_delete.load(Ordering::SeqCst) {
            return Err(DirError::Network);
        }
        *self.row.lock().unwrap() = None;
        Ok(())
    }
    fn sign_out_other_sessions(&self) -> Result<(), DirError> {
        self.revokes.fetch_add(1, Ordering::SeqCst);
        self.log.lock().unwrap().push("revoke");
        if self.fail_revoke.load(Ordering::SeqCst) {
            return Err(DirError::Network);
        }
        Ok(())
    }
}

/// The in-memory key directory that also counts pairing requests.
#[derive(Default)]
struct CountingDir {
    inner: MemoryDirectory,
    requests: AtomicUsize,
    fail_commit: AtomicBool,
    /// Runs inside every commit, before it lands: a sign-out in the middle of a rotation.
    on_commit: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
    log: Log,
}

impl KeyDirectory for CountingDir {
    fn epoch(&self) -> Result<u64, DirError> {
        self.inner.epoch()
    }
    fn devices(&self) -> Result<Vec<DeviceInfo>, DirError> {
        self.inner.devices()
    }
    fn wrapped_for(&self, id: &DeviceId) -> Result<Option<WrappedKeyring>, DirError> {
        self.inner.wrapped_for(id)
    }
    fn recovery(&self) -> Result<Option<(RecoveryRecipient, WrappedKeyring)>, DirError> {
        self.inner.recovery()
    }
    fn has_account_key(&self) -> Result<bool, DirError> {
        self.inner.has_account_key()
    }
    fn commit(&self, expected: u64, c: Commit) -> Result<u64, DirError> {
        if self.fail_commit.load(Ordering::SeqCst) {
            return Err(DirError::Network);
        }
        self.log.lock().unwrap().push("rotate");
        if let Some(hook) = &*self.on_commit.lock().unwrap() {
            hook();
        }
        self.inner.commit(expected, c)
    }
    fn request_approval(&self, d: DeviceInfo, commit: [u8; 32]) -> Result<(), DirError> {
        self.requests.fetch_add(1, Ordering::SeqCst);
        self.inner.request_approval(d, commit)
    }
    fn pending(&self) -> Result<Vec<ApprovalRequest>, DirError> {
        self.inner.pending()
    }
    fn respond(&self, id: &DeviceId, r: PairResponse) -> Result<(), DirError> {
        self.inner.respond(id, r)
    }
    fn reveal(&self, id: &DeviceId, nonce: [u8; 16]) -> Result<(), DirError> {
        self.inner.reveal(id, nonce)
    }
    fn deny(&self, id: &DeviceId) -> Result<(), DirError> {
        self.inner.deny(id)
    }
}

/// One account: its key directory and its escrow table.
struct World {
    dir: Arc<CountingDir>,
    escrow: Arc<FakeEscrow>,
}

fn account() -> Account {
    Account {
        email: "a@b.c".into(),
    }
}

impl World {
    fn new() -> World {
        let log = Log::default();
        World {
            dir: Arc::new(CountingDir {
                log: log.clone(),
                ..CountingDir::default()
            }),
            escrow: Arc::new(FakeEscrow::with_log(log)),
        }
    }

    /// What happened since the last call, in order.
    fn events(&self) -> Vec<&'static str> {
        std::mem::take(&mut *self.escrow.log.lock().unwrap())
    }

    /// A PC on this account, with escrow when `easy_capable` is set.
    fn pc(&self, name: &str, escrow: bool) -> DirectoryKeys {
        let keys = DirectoryKeys::new(
            self.dir.clone(),
            Arc::new(MemoryKeyStore::new()),
            name.into(),
            KdfParams::FLOOR,
        );
        if escrow {
            keys.with_escrow(self.escrow.clone())
        } else {
            keys
        }
    }

    /// A new account whose first PC set it up, with the code it showed.
    fn started(&self) -> (DirectoryKeys, RecoveryText) {
        let a = self.pc("desk", true);
        match a.prepare_first(&account(), EscrowMode::Easy).unwrap() {
            KeyOutcome::NewRecovery(code) => (a, code),
            other => panic!("expected a recovery code, got {other:?}"),
        }
    }

    fn requests(&self) -> usize {
        self.dir.requests.load(Ordering::SeqCst)
    }

    fn generation(&self) -> u32 {
        self.dir.recovery().unwrap().unwrap().0.id
    }
}

fn waiting(keys: &DirectoryKeys) -> bool {
    matches!(
        keys.prepare(&account()).unwrap(),
        KeyOutcome::AwaitingApproval { .. }
    )
}

fn device_id_of_other(keys: &DirectoryKeys) -> String {
    keys.view(&account())
        .unwrap()
        .devices
        .into_iter()
        .find(|d| !d.this_device)
        .unwrap()
        .id
}

fn new_code(done: KeyDone) -> RecoveryText {
    match done {
        KeyDone::NewRecovery(code) => code,
        other => panic!("expected a new recovery code, got {other:?}"),
    }
}

#[test]
fn a_new_account_stores_its_code_in_escrow() {
    let w = World::new();
    let (a, code) = w.started();
    assert!(w.escrow.holds(&code, 1), "generation 1, the code shown");
    assert_eq!(a.mode(), Ok(EscrowMode::Easy));
    assert_eq!(a.escrow_status(), EscrowStatus::Stored);
}

#[test]
fn a_new_device_goes_straight_to_ready_from_escrow() {
    let w = World::new();
    let (a, _) = w.started();
    let b = w.pc("laptop", true);
    assert_eq!(b.prepare(&account()), Ok(KeyOutcome::Ready));
    assert!(b.keyring().is_ok());
    assert_eq!(w.requests(), 0, "no pairing request was made");
    assert_eq!(a.view(&account()).unwrap().devices.len(), 2);
    assert!(a.view(&account()).unwrap().pending.is_empty());
}

#[test]
fn a_stale_escrow_falls_back_to_pairing_once() {
    let w = World::new();
    let (a, _) = w.started();
    // The upload after the rotation fails, so the row keeps generation 1 while 2 is live.
    FakeEscrow::fail(&w.escrow.fail_put, true);
    new_code(a.act(&account(), &KeyAction::RegenerateRecovery).unwrap());
    assert_eq!(w.generation(), 2);
    assert_eq!(w.escrow.row().map(|r| r.1), Some(1));

    let b = w.pc("laptop", true);
    let reads = w.escrow.reads();
    assert!(waiting(&b));
    assert_eq!(w.escrow.reads(), reads + 1, "one try of the escrow");
    assert_eq!(w.requests(), 1, "one request");
    assert!(b.keyring().is_err(), "nothing was unlocked");
    // Asking again, while the request is open, touches neither.
    assert!(waiting(&b));
    assert_eq!((w.escrow.reads(), w.requests()), (reads + 1, 1));
}

#[test]
fn a_denied_request_sends_the_device_back_to_one_more_escrow_try() {
    let w = World::new();
    let (a, _) = w.started();
    FakeEscrow::fail(&w.escrow.fail_put, true);
    new_code(a.act(&account(), &KeyAction::RegenerateRecovery).unwrap());
    let b = w.pc("laptop", true);
    assert!(waiting(&b));
    let id = a.view(&account()).unwrap().pending[0].id.clone();
    a.act(&account(), &KeyAction::Deny(id)).unwrap();

    // Locked again: the escrow is tried exactly once more, then a new request goes out.
    let (reads, requests) = (w.escrow.reads(), w.requests());
    assert!(waiting(&b));
    assert_eq!(w.escrow.reads(), reads + 1);
    assert_eq!(w.requests(), requests + 1);
    assert!(b.keyring().is_err());
}

#[test]
fn a_row_for_another_generation_is_never_used_even_with_the_right_code() {
    let w = World::new();
    let (_, code) = w.started();
    // The code is the live one, but the row says generation 6 while 1 is live. Without the
    // stale-generation guard `recover` would open the account here.
    w.escrow.set_row(code.reveal().as_bytes(), 6);
    let epoch = w.dir.epoch().unwrap();
    let b = w.pc("laptop", true);
    assert!(waiting(&b));
    assert!(b.keyring().is_err(), "the guard kept the device locked");
    assert_eq!(w.dir.epoch().unwrap(), epoch, "no commit was made");
    assert_eq!(w.requests(), 1);
}

#[test]
fn a_missing_row_falls_back_to_pairing() {
    let w = World::new();
    let (_, _) = w.started();
    *w.escrow.row.lock().unwrap() = None;
    let b = w.pc("laptop", true);
    assert!(waiting(&b));
    assert_eq!(w.requests(), 1);
}

#[test]
fn a_failed_read_falls_back_to_pairing() {
    let w = World::new();
    let (_, _) = w.started();
    FakeEscrow::fail(&w.escrow.fail_read, true);
    let b = w.pc("laptop", true);
    assert!(waiting(&b));
    assert_eq!((w.escrow.reads(), w.requests()), (1, 1));
}

#[test]
fn a_wrong_code_leaves_the_device_locked_and_the_account_unchanged() {
    let w = World::new();
    let (a, _) = w.started();
    // Right generation, wrong code: it parses, but it opens nothing.
    let other = RecoveryCode::generate().unwrap();
    let row = other.display();
    w.escrow.set_row(row.as_bytes(), 1);
    let epoch = w.dir.epoch().unwrap();

    let b = w.pc("laptop", true);
    assert!(waiting(&b));
    assert!(b.keyring().is_err());
    assert_eq!(w.dir.epoch().unwrap(), epoch, "no commit was made");
    assert_eq!(w.requests(), 1);
    assert_eq!(a.view(&account()).unwrap().devices.len(), 1);
}

#[test]
fn a_row_that_is_not_a_code_falls_back_to_pairing() {
    let w = World::new();
    let (_, _) = w.started();
    w.escrow.set_row(b"not a recovery code", 1);
    let b = w.pc("laptop", true);
    assert!(waiting(&b));
    assert_eq!(w.requests(), 1);
}

#[test]
fn an_existing_account_is_never_escrowed_by_itself() {
    let w = World::new();
    // The account was set up without escrow (an older build, or Strict).
    let old = w.pc("desk", false);
    assert!(matches!(
        old.prepare(&account()).unwrap(),
        KeyOutcome::NewRecovery(_)
    ));
    assert!(w.escrow.row().is_none());

    // A PC that can escrow signs in: it pairs, and nothing is uploaded, not even once Ready.
    let b = w.pc("laptop", true);
    assert!(waiting(&b));
    old.view(&account()).unwrap(); // the old device sees the request and answers it
    assert!(waiting(&b), "the code shows once answered");
    let id = old.view(&account()).unwrap().pending[0].id.clone();
    old.act(&account(), &KeyAction::Approve(id)).unwrap();
    b.act(&account(), &KeyAction::ConfirmPairing).unwrap();
    assert_eq!(b.prepare(&account()), Ok(KeyOutcome::Ready));
    assert_eq!(b.mode(), Ok(EscrowMode::Strict));
    assert_eq!(w.escrow.puts(), 0);
    assert!(w.escrow.row().is_none());
}

#[test]
fn removing_a_device_on_an_easy_account_refreshes_the_escrow() {
    let w = World::new();
    let (a, _) = w.started();
    let b = w.pc("laptop", true);
    assert_eq!(b.prepare(&account()), Ok(KeyOutcome::Ready));
    let id = device_id_of_other(&a);
    let code = new_code(a.act(&account(), &KeyAction::Remove(id)).unwrap());
    assert_eq!(w.generation(), 2);
    assert!(w.escrow.holds(&code, 2));
}

#[test]
fn regenerating_the_code_on_an_easy_account_refreshes_the_escrow() {
    let w = World::new();
    let (a, _) = w.started();
    let code = new_code(a.act(&account(), &KeyAction::RegenerateRecovery).unwrap());
    assert!(w.escrow.holds(&code, 2));
    // A new device unlocks with the refreshed row.
    let b = w.pc("laptop", true);
    assert_eq!(b.prepare(&account()), Ok(KeyOutcome::Ready));
}

#[test]
fn rotating_a_strict_account_uploads_nothing() {
    let w = World::new();
    let (a, _) = w.started();
    a.set_mode(&account(), EscrowMode::Strict).unwrap();
    let puts = w.escrow.puts();
    new_code(a.act(&account(), &KeyAction::RegenerateRecovery).unwrap());
    assert_eq!(w.escrow.puts(), puts);
    assert!(w.escrow.row().is_none());
}

#[test]
fn strict_deletes_the_row_and_rotates_without_uploading_the_new_code() {
    let w = World::new();
    let (a, old) = w.started();
    let puts = w.escrow.puts();
    let change = a.set_mode(&account(), EscrowMode::Strict).unwrap();
    assert!(!change.escrowed);
    assert!(w.escrow.row().is_none());
    assert_eq!(w.escrow.puts(), puts, "the new code never went up");
    assert_eq!(w.generation(), 2, "the recovery code was rotated");
    assert_ne!(change.code.reveal(), old.reveal());
    assert_eq!(a.mode(), Ok(EscrowMode::Strict));
    // New devices pair now.
    assert!(waiting(&w.pc("laptop", true)));
}

#[test]
fn strict_changes_nothing_when_the_row_cannot_be_deleted() {
    let w = World::new();
    let (a, code) = w.started();
    FakeEscrow::fail(&w.escrow.fail_delete, true);
    assert_eq!(
        a.set_mode(&account(), EscrowMode::Strict),
        Err(ModeError::Failed(SyncError::Network))
    );
    assert_eq!(w.generation(), 1, "no rotation");
    assert!(w.escrow.holds(&code, 1));
}

#[test]
fn easy_stores_a_new_code_and_a_failed_upload_still_returns_it() {
    let w = World::new();
    let (a, _) = w.started();
    a.set_mode(&account(), EscrowMode::Strict).unwrap();

    let change = a.set_mode(&account(), EscrowMode::Easy).unwrap();
    assert!(change.escrowed);
    assert!(w.escrow.holds(&change.code, 3));
    assert_eq!(a.mode(), Ok(EscrowMode::Easy));
    assert_eq!(
        w.pc("laptop", true).prepare(&account()),
        Ok(KeyOutcome::Ready)
    );

    // Back to Strict, then Easy with the upload down: the account stays Strict, the code is kept.
    a.set_mode(&account(), EscrowMode::Strict).unwrap();
    FakeEscrow::fail(&w.escrow.fail_put, true);
    let change = a.set_mode(&account(), EscrowMode::Easy).unwrap();
    assert!(!change.escrowed);
    assert_eq!(a.mode(), Ok(EscrowMode::Strict));
    assert!(!change.code.reveal().is_empty());
}

#[test]
fn a_build_without_escrow_is_strict_and_cannot_switch() {
    let w = World::new();
    let a = w.pc("desk", false);
    assert!(matches!(
        a.prepare(&account()).unwrap(),
        KeyOutcome::NewRecovery(_)
    ));
    assert_eq!(a.mode(), Ok(EscrowMode::Strict));
    assert_eq!(
        a.set_mode(&account(), EscrowMode::Easy),
        Err(ModeError::Failed(SyncError::Unavailable))
    );
}

#[test]
fn a_planted_row_does_not_make_the_account_easy() {
    let w = World::new();
    let (a, old_code) = w.started();
    a.set_mode(&account(), EscrowMode::Strict).unwrap();
    let live = u64::from(w.generation());
    let mut rows = planted();
    rows.push(("old code", old_code.reveal().as_bytes().to_vec()));
    for (name, data) in rows {
        w.escrow.set_row(&data, live);
        assert_eq!(a.mode(), Ok(EscrowMode::Strict), "{name}");
    }
}

/// Rows a server could plant: garbage and a well-formed code that opens nothing.
fn planted() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("garbage", b"not a recovery code".to_vec()),
        (
            "wrong code",
            RecoveryCode::generate()
                .unwrap()
                .display()
                .as_bytes()
                .to_vec(),
        ),
    ]
}

/// A Strict account with a second device and a planted escrow row. Returns the first device, the
/// id of the second, and the number of uploads so far.
fn strict_with_row(w: &World, data: &[u8]) -> (DirectoryKeys, String, usize) {
    let (a, _) = w.started();
    let b = w.pc("laptop", true);
    assert_eq!(b.prepare(&account()), Ok(KeyOutcome::Ready));
    a.set_mode(&account(), EscrowMode::Strict).unwrap();
    w.escrow.set_row(data, u64::from(w.generation()));
    let id = device_id_of_other(&a);
    (a, id, w.escrow.puts())
}

#[test]
fn a_planted_row_on_a_strict_account_never_turns_a_rotation_into_an_upload() {
    for (name, data) in planted() {
        for remove in [false, true] {
            let w = World::new();
            let (a, other, puts) = strict_with_row(&w, &data);
            let action = if remove {
                KeyAction::Remove(other)
            } else {
                KeyAction::RegenerateRecovery
            };
            let code = new_code(a.act(&account(), &action).unwrap());
            let what = format!("{name}, remove={remove}");
            assert!(!code.reveal().is_empty(), "{what}");
            assert_eq!(w.escrow.puts(), puts, "{what}: nothing was uploaded");
            assert!(w.escrow.row().is_none(), "{what}: the planted row is gone");
            assert_eq!(a.escrow_status(), EscrowStatus::NotUsed, "{what}");
            assert_eq!(
                w.escrow.revokes(),
                0,
                "{what}: a Strict account revokes nothing"
            );
            assert_eq!(a.mode(), Ok(EscrowMode::Strict), "{what}");
            // A new device still has to pair.
            assert!(waiting(&w.pc("phone", true)), "{what}");
        }
    }
}

#[test]
fn a_row_deleted_between_the_check_and_the_upload_is_not_brought_back() {
    let w = World::new();
    let (a, _) = w.started();
    let b = w.pc("laptop", true);
    assert_eq!(b.prepare(&account()), Ok(KeyOutcome::Ready));
    let id = device_id_of_other(&a);
    let puts = w.escrow.puts();
    // Another device switches to Strict right after this one has checked the row.
    w.escrow.clear_after(w.escrow.reads() + 1);
    let code = new_code(a.act(&account(), &KeyAction::Remove(id)).unwrap());
    assert!(!code.reveal().is_empty(), "the new code is still shown");
    assert_eq!(w.escrow.puts(), puts, "nothing was uploaded");
    assert!(w.escrow.row().is_none());
    assert_eq!(a.escrow_status(), EscrowStatus::NotUsed);
}

#[test]
fn removing_a_device_on_an_easy_account_ends_other_sessions_before_the_new_code_goes_up() {
    let w = World::new();
    let (a, _) = w.started();
    let b = w.pc("laptop", true);
    assert_eq!(b.prepare(&account()), Ok(KeyOutcome::Ready));
    let id = device_id_of_other(&a);
    w.events();
    let code = new_code(a.act(&account(), &KeyAction::Remove(id)).unwrap());
    assert_eq!(w.events(), ["revoke", "rotate", "put"]);
    assert!(w.escrow.holds(&code, 2));
    assert_eq!(a.escrow_status(), EscrowStatus::Stored);
}

#[test]
fn a_session_that_cannot_be_ended_leaves_the_removed_account_strict() {
    let w = World::new();
    let (a, _) = w.started();
    let b = w.pc("laptop", true);
    assert_eq!(b.prepare(&account()), Ok(KeyOutcome::Ready));
    let id = device_id_of_other(&a);
    let puts = w.escrow.puts();
    FakeEscrow::fail(&w.escrow.fail_revoke, true);
    w.events();
    let code = new_code(a.act(&account(), &KeyAction::Remove(id)).unwrap());
    assert_eq!(
        w.events(),
        ["revoke", "rotate"],
        "no upload after a failed revoke"
    );
    assert_eq!(w.escrow.puts(), puts);
    assert!(
        w.escrow.row().is_none(),
        "the old row cannot be read any more"
    );
    assert_eq!(a.escrow_status(), EscrowStatus::NotStored);
    assert!(!code.reveal().is_empty(), "the code is still shown");
    assert_eq!(a.mode(), Ok(EscrowMode::Strict));
}

#[test]
fn regenerating_the_code_does_not_end_other_sessions() {
    let w = World::new();
    let (a, _) = w.started();
    new_code(a.act(&account(), &KeyAction::RegenerateRecovery).unwrap());
    assert_eq!(w.escrow.revokes(), 0);
}

#[test]
fn a_failed_upload_after_a_rotation_is_reported() {
    let w = World::new();
    let (a, _) = w.started();
    FakeEscrow::fail(&w.escrow.fail_put, true);
    let code = new_code(a.act(&account(), &KeyAction::RegenerateRecovery).unwrap());
    assert!(!code.reveal().is_empty());
    assert_eq!(a.escrow_status(), EscrowStatus::NotStored);
    // The next rotation that works clears it.
    FakeEscrow::fail(&w.escrow.fail_put, false);
    // The old row is stale now, so this account counts as Strict until Easy is chosen again.
    new_code(a.act(&account(), &KeyAction::RegenerateRecovery).unwrap());
    assert_eq!(a.escrow_status(), EscrowStatus::NotUsed);
}

#[test]
fn the_first_setup_reports_whether_the_code_was_stored() {
    let w = World::new();
    FakeEscrow::fail(&w.escrow.fail_put, true);
    let a = w.pc("desk", true);
    assert!(matches!(
        a.prepare_first(&account(), EscrowMode::Easy).unwrap(),
        KeyOutcome::NewRecovery(_)
    ));
    assert_eq!(a.escrow_status(), EscrowStatus::NotStored);
    assert!(w.escrow.row().is_none());
}

#[test]
fn switching_to_easy_ends_other_sessions_first_and_stops_if_that_fails() {
    let w = World::new();
    let (a, _) = w.started();
    a.set_mode(&account(), EscrowMode::Strict).unwrap();
    let (generation, puts) = (w.generation(), w.escrow.puts());

    FakeEscrow::fail(&w.escrow.fail_revoke, true);
    w.events();
    assert_eq!(
        a.set_mode(&account(), EscrowMode::Easy),
        Err(ModeError::Failed(SyncError::Network))
    );
    assert_eq!(
        w.events(),
        ["revoke"],
        "nothing changed after the failed revoke"
    );
    assert_eq!(w.generation(), generation);
    assert_eq!(w.escrow.puts(), puts);

    FakeEscrow::fail(&w.escrow.fail_revoke, false);
    let change = a.set_mode(&account(), EscrowMode::Easy).unwrap();
    assert_eq!(w.events(), ["revoke", "rotate", "put"]);
    assert!(change.escrowed);
}

#[test]
fn a_strict_switch_that_stops_after_the_delete_says_so_and_can_be_repeated() {
    let w = World::new();
    let (a, _) = w.started();
    FakeEscrow::fail(&w.dir.fail_commit, true);
    let result = a.set_mode(&account(), EscrowMode::Strict);
    assert!(
        matches!(result, Err(ModeError::RotationPending(_))),
        "{result:?}"
    );
    assert!(w.escrow.row().is_none(), "the row is deleted");
    assert_eq!(w.generation(), 1, "the old code is still live");
    assert_eq!(a.mode(), Ok(EscrowMode::Strict));

    FakeEscrow::fail(&w.dir.fail_commit, false);
    let change = a.set_mode(&account(), EscrowMode::Strict).unwrap();
    assert!(!change.escrowed);
    assert_eq!(w.generation(), 2);
}

/// Collects what `tracing` writes.
#[derive(Clone, Default)]
struct LogBuf(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for LogBuf {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// One run through every escrow path that logs. Returns the codes it showed.
fn logged_flow() -> Vec<RecoveryText> {
    let w = World::new();
    let (a, first) = w.started();
    let b = w.pc("laptop", true);
    assert_eq!(b.prepare(&account()), Ok(KeyOutcome::Ready));
    let second = new_code(a.act(&account(), &KeyAction::RegenerateRecovery).unwrap());
    let third = a.set_mode(&account(), EscrowMode::Strict).unwrap().code;
    FakeEscrow::fail(&w.escrow.fail_read, true);
    assert!(waiting(&w.pc("phone", true)));
    vec![first, second, third]
}

#[test]
fn the_logs_never_hold_a_code() {
    // Run once with no subscriber so every call site is registered before one is installed.
    // `tracing` can otherwise cache "disabled" for a call site that another test thread first
    // reaches while the subscriber below is being set up.
    logged_flow();

    let logs = LogBuf::default();
    let writer = logs.clone();
    let sub = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    let _guard = tracing::subscriber::set_default(sub);
    let codes = logged_flow();

    let text = String::from_utf8(logs.0.lock().unwrap().clone()).unwrap();
    assert!(text.contains("sync escrow stored"), "the flow was logged");
    for code in &codes {
        let digits = code.reveal().replace('-', "");
        assert!(!text.contains(code.reveal()) && !text.contains(&digits));
    }
}

mod first_mode;
mod gate;
