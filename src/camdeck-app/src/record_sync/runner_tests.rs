//! [`Records`] against the mock backend.

use std::sync::{OnceLock, Weak};

use camdeck_config::model::{CameraConfig, LanguagePref};
use camdeck_core::ids::{DeviceId, PresetKey, ProviderId};
use camdeck_core::secret::InMemorySecretStore;
use camdeck_sync::records::Row;

use super::*;
use crate::cloud::auth;
use crate::cloud::mock::MockSupabase;
use crate::cloud::pkce::challenge_of;
use crate::cloud::records::SupabaseRecords;
use crate::cloud::session::Sessions;
use crate::record_sync::mapper;

const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
const NOW: u64 = 1_800_000_000_000;

struct Fixed(Keyring);

impl KeyringSource for Fixed {
    fn keyring(&self) -> Result<Keyring, SyncError> {
        Ok(self.0.clone())
    }
}

struct Locked;

impl KeyringSource for Locked {
    fn keyring(&self) -> Result<Keyring, SyncError> {
        Err(SyncError::Key)
    }
}

fn transport(mock: &Arc<MockSupabase>) -> Arc<SupabaseRecords> {
    let s = Arc::new(Sessions::new(
        mock.clone(),
        Arc::new(InMemorySecretStore::new()),
    ));
    let code = mock.issue_code_as(&challenge_of(VERIFIER), MockSupabase::USER);
    let t = auth::exchange(s.http(), &code, VERIFIER, s.now()).expect("exchange");
    s.begin(t).expect("begin");
    Arc::new(SupabaseRecords::new(s))
}

fn records(
    mock: &Arc<MockSupabase>,
    keys: Arc<dyn KeyringSource>,
    dir: &tempfile::TempDir,
) -> Records {
    Records::with_clock(
        transport(mock),
        keys,
        StateFile::in_home(dir.path()),
        Box::new(|| NOW),
    )
}

/// Records whose clock signs out once while `arm` is set, the way a sign-out lands while a
/// phase runs on its worker thread.
fn racing(mock: &Arc<MockSupabase>, dir: &tempfile::TempDir) -> (Arc<Records>, Arc<AtomicBool>) {
    let arm = Arc::new(AtomicBool::new(false));
    let slot: Arc<OnceLock<Weak<Records>>> = Arc::new(OnceLock::new());
    let (a, s) = (arm.clone(), slot.clone());
    let r = Arc::new(Records::with_clock(
        transport(mock),
        Arc::new(Fixed(Keyring::generate().expect("keyring"))),
        StateFile::in_home(dir.path()),
        Box::new(move || {
            if a.swap(false, Ordering::AcqRel)
                && let Some(r) = s.get().and_then(Weak::upgrade)
            {
                r.cancel();
            }
            NOW
        }),
    ));
    assert!(slot.set(Arc::downgrade(&r)).is_ok());
    (r, arm)
}

fn cam(id: &str) -> CameraConfig {
    CameraConfig::new(
        DeviceId::new(id),
        "Front door",
        ProviderId::new("lan"),
        PresetKey::new("generic"),
        "192.0.2.10",
    )
}

/// One full round the way the app runs it.
fn round(r: &Records, cfg: &mut Config) -> Result<SyncReport, SyncError> {
    let (changes, base) = r.pull(cfg)?;
    mapper::apply(cfg, &base.keep_edits(&mapper::items(cfg), changes));
    r.push(cfg)
}

#[test]
fn a_round_moves_a_camera_between_two_pcs() {
    let mock = Arc::new(MockSupabase::new());
    mock.set_now_ms(NOW);
    let keys: Arc<dyn KeyringSource> = Arc::new(Fixed(Keyring::generate().expect("keyring")));
    let (da, db) = (
        tempfile::tempdir().expect("dir"),
        tempfile::tempdir().expect("dir"),
    );
    let (a, b) = (records(&mock, keys.clone(), &da), records(&mock, keys, &db));
    let mut ca = Config::default();
    ca.camera.push(cam("lan:aa"));
    ca.ui.language = LanguagePref::Vi;
    let report = round(&a, &mut ca).expect("a");
    assert_eq!(report.pushed, 2);
    assert_eq!(report.at, i64::try_from(NOW / 1000).expect("secs"));

    let mut cb = Config::default();
    let (changes, _) = b.pull(&cb).expect("pull");
    assert_eq!(changes.len(), 2);
    mapper::apply(&mut cb, &changes);
    b.push(&cb).expect("push");
    assert_eq!(cb.camera.len(), 1);
    assert_eq!(cb.ui.language, LanguagePref::Vi);
}

#[test]
fn a_push_without_a_pull_is_refused() {
    let mock = Arc::new(MockSupabase::new());
    let dir = tempfile::tempdir().expect("dir");
    let r = records(
        &mock,
        Arc::new(Fixed(Keyring::generate().expect("keyring"))),
        &dir,
    );
    assert_eq!(r.push(&Config::default()), Err(SyncError::Cancelled));
}

#[test]
fn dirty_follows_synced_fields_only() {
    let mock = Arc::new(MockSupabase::new());
    mock.set_now_ms(NOW);
    let dir = tempfile::tempdir().expect("dir");
    let r = records(
        &mock,
        Arc::new(Fixed(Keyring::generate().expect("keyring"))),
        &dir,
    );
    let mut cfg = Config::default();
    assert!(r.dirty(&cfg), "nothing pushed yet");
    round(&r, &mut cfg).expect("round");
    assert!(!r.dirty(&cfg));
    cfg.ui.close_to_tray = !cfg.ui.close_to_tray;
    assert!(!r.dirty(&cfg), "a local-only field does not count");
    cfg.camera.push(cam("lan:aa"));
    assert!(r.dirty(&cfg));
}

#[test]
fn forget_drops_the_round_and_the_state_file() {
    let mock = Arc::new(MockSupabase::new());
    mock.set_now_ms(NOW);
    let dir = tempfile::tempdir().expect("dir");
    let r = records(
        &mock,
        Arc::new(Fixed(Keyring::generate().expect("keyring"))),
        &dir,
    );
    let mut cfg = Config::default();
    round(&r, &mut cfg).expect("round");
    assert!(
        dir.path()
            .join(super::super::state_file::STATE_FILE)
            .exists()
    );
    r.pull(&cfg).expect("pull");
    r.forget();
    assert_eq!(r.push(&cfg), Err(SyncError::Cancelled));
    assert!(
        !dir.path()
            .join(super::super::state_file::STATE_FILE)
            .exists()
    );
    assert!(r.dirty(&cfg));
}

#[test]
fn errors_map_to_what_the_user_can_do() {
    let mock = Arc::new(MockSupabase::new());
    mock.set_now_ms(NOW);
    let dir = tempfile::tempdir().expect("dir");
    let locked = records(&mock, Arc::new(Locked), &dir);
    assert_eq!(locked.pull(&Config::default()).err(), Some(SyncError::Key));

    let r = records(
        &mock,
        Arc::new(Fixed(Keyring::generate().expect("keyring"))),
        &dir,
    );
    mock.offline_next();
    assert_eq!(r.pull(&Config::default()).err(), Some(SyncError::Network));
    assert_eq!(
        NoRecords.pull(&Config::default()).err(),
        Some(SyncError::Unavailable)
    );
    assert!(!NoRecords.dirty(&Config::default()));
}

#[test]
fn a_damaged_state_file_is_a_disk_error_once() {
    let mock = Arc::new(MockSupabase::new());
    mock.set_now_ms(NOW);
    let dir = tempfile::tempdir().expect("dir");
    let r = records(
        &mock,
        Arc::new(Fixed(Keyring::generate().expect("keyring"))),
        &dir,
    );
    std::fs::write(dir.path().join("record-sync.json"), b"{oops").expect("damage");
    assert_eq!(r.pull(&Config::default()).err(), Some(SyncError::Disk));
    r.pull(&Config::default())
        .expect("the retry starts fresh, the damaged file is set aside");
}

#[test]
fn a_pull_cut_by_a_sign_out_is_refused() {
    let mock = Arc::new(MockSupabase::new());
    mock.set_now_ms(NOW);
    let dir = tempfile::tempdir().expect("dir");
    let (r, arm) = racing(&mock, &dir);
    let cfg = Config::default();
    arm.store(true, Ordering::Release);
    assert_eq!(r.pull(&cfg).err(), Some(SyncError::Cancelled));
    assert_eq!(
        r.push(&cfg),
        Err(SyncError::Cancelled),
        "nothing left to push"
    );
    r.pull(&cfg).expect("the next round runs");
}

#[test]
fn a_push_cut_by_a_sign_out_does_not_count() {
    let mock = Arc::new(MockSupabase::new());
    mock.set_now_ms(NOW);
    let dir = tempfile::tempdir().expect("dir");
    let (r, arm) = racing(&mock, &dir);
    let cfg = Config::default();
    r.pull(&cfg).expect("pull");
    arm.store(true, Ordering::Release);
    assert_eq!(r.push(&cfg), Err(SyncError::Cancelled));
    assert!(r.dirty(&cfg), "the next account pushes again");
}

/// A transport that runs `forget` on its records right after the first batch is stored, the way
/// a sign-out with "remove sync data" lands while a push is on the wire.
struct ForgetAfterPut {
    inner: Arc<SupabaseRecords>,
    victim: Arc<OnceLock<Weak<Records>>>,
    armed: AtomicBool,
}

impl RecordTransport for ForgetAfterPut {
    fn user_id(&self) -> Option<String> {
        self.inner.user_id()
    }
    fn list(&self, since: Option<&str>) -> Result<Vec<Row>, TransportError> {
        self.inner.list(since)
    }
    fn fetch(&self, ids: &[String]) -> Result<Vec<Row>, TransportError> {
        self.inner.fetch(ids)
    }
    fn put(&self, rows: &[Row]) -> Result<usize, TransportError> {
        let stored = self.inner.put(rows);
        if self.armed.swap(false, Ordering::AcqRel)
            && let Some(r) = self.victim.get().and_then(Weak::upgrade)
        {
            r.forget();
        }
        stored
    }
}

fn puts(mock: &MockSupabase) -> usize {
    mock.log()
        .iter()
        .filter(|l| l.starts_with("POST /rest/v1/rpc/put_records"))
        .count()
}

#[test]
fn a_forget_during_a_push_leaves_no_state_file_and_no_more_batches() {
    let mock = Arc::new(MockSupabase::new());
    mock.set_now_ms(NOW);
    let dir = tempfile::tempdir().expect("dir");
    let victim: Arc<OnceLock<Weak<Records>>> = Arc::new(OnceLock::new());
    let trap = Arc::new(ForgetAfterPut {
        inner: transport(&mock),
        victim: victim.clone(),
        armed: AtomicBool::new(false),
    });
    let r = Arc::new(Records::with_clock(
        trap.clone(),
        Arc::new(Fixed(Keyring::generate().expect("keyring"))),
        StateFile::in_home(dir.path()),
        Box::new(|| NOW),
    ));
    assert!(victim.set(Arc::downgrade(&r)).is_ok());

    // More than one batch of rows (100 a batch), so a second put is there to be refused.
    let mut cfg = Config::default();
    for n in 0..101 {
        let mut c = cam(&format!("lan:{n:03}"));
        c.host = format!("192.0.2.{}", n + 1);
        cfg.camera.push(c);
    }
    r.pull(&cfg).expect("pull");
    trap.armed.store(true, Ordering::Release);
    assert_eq!(r.push(&cfg), Err(SyncError::Cancelled));
    assert_eq!(puts(&mock), 1, "the batches after the forget are not sent");
    assert!(
        !dir.path()
            .join(super::super::state_file::STATE_FILE)
            .exists(),
        "the old round does not bring the state file back"
    );
}

#[test]
fn cancel_drops_the_round_but_keeps_the_state_file() {
    let mock = Arc::new(MockSupabase::new());
    mock.set_now_ms(NOW);
    let dir = tempfile::tempdir().expect("dir");
    let r = records(
        &mock,
        Arc::new(Fixed(Keyring::generate().expect("keyring"))),
        &dir,
    );
    let mut cfg = Config::default();
    round(&r, &mut cfg).expect("round");
    r.pull(&cfg).expect("pull");
    r.cancel();
    assert_eq!(r.push(&cfg), Err(SyncError::Cancelled));
    assert!(
        dir.path()
            .join(super::super::state_file::STATE_FILE)
            .exists()
    );
}

#[test]
fn connection_and_clock_failures_carry_a_reason_code() {
    use crate::cloud::diag::Reason;
    let cases = [
        (
            RoundError::Transport(TransportError::Offline),
            Some(Reason::Offline),
        ),
        (
            RoundError::Transport(TransportError::Server),
            Some(Reason::Network),
        ),
        (
            RoundError::Transport(TransportError::Limited),
            Some(Reason::Network),
        ),
        (
            RoundError::Clock(HlcError::TooFarAhead),
            Some(Reason::ClockSkew),
        ),
        (RoundError::Clock(HlcError::Malformed), None),
        (RoundError::Cancelled, None),
    ];
    for (e, reason) in cases {
        assert_eq!(round_reason(&e), reason);
    }
}

#[path = "runner_signin_tests.rs"]
mod signin;
