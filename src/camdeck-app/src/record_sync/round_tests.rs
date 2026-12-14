//! Contract tests of a round against the mock backend: two devices on one account.

use std::sync::Arc;

use camdeck_config::model::{CameraConfig, LanguagePref};
use camdeck_core::ids::{DeviceId, PresetKey, ProviderId};
use camdeck_core::secret::InMemorySecretStore;

use super::*;
use crate::cloud::auth;
use crate::cloud::mock::MockSupabase;
use crate::cloud::pkce::challenge_of;
use crate::cloud::records::SupabaseRecords;
use crate::cloud::session::Sessions;
use crate::record_sync::mapper;

const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
const NOW: u64 = 1_800_000_000_000;

fn signed_in(mock: &Arc<MockSupabase>) -> SupabaseRecords {
    let s = Arc::new(Sessions::new(
        mock.clone(),
        Arc::new(InMemorySecretStore::new()),
    ));
    let code = mock.issue_code_as(&challenge_of(VERIFIER), MockSupabase::USER);
    let t = auth::exchange(s.http(), &code, VERIFIER, s.now()).expect("exchange");
    s.begin(t).expect("begin");
    SupabaseRecords::new(s)
}

/// One PC: its config, its state file and its own session on the shared account.
struct Device {
    cfg: Config,
    file: StateFile,
    t: SupabaseRecords,
    first: bool,
    _dir: tempfile::TempDir,
}

impl Device {
    fn new(mock: &Arc<MockSupabase>) -> Device {
        let dir = tempfile::tempdir().expect("dir");
        Device {
            cfg: Config::default(),
            file: StateFile::in_home(dir.path()),
            t: signed_in(mock),
            first: true,
            _dir: dir,
        }
    }

    fn start(&self, keyring: &Keyring, now: u64) -> Result<Started, RoundError> {
        start(
            &self.t,
            keyring,
            &self.file,
            &self.cfg,
            now,
            self.first,
            &|| true,
        )
    }

    fn sync(&mut self, keyring: &Keyring, now: u64) -> Result<SyncReport, RoundError> {
        let started = self.start(keyring, now)?;
        mapper::apply(&mut self.cfg, &started.changes);
        let out = finish(
            &self.t,
            keyring,
            &self.file,
            started.pending,
            &self.cfg,
            now,
            &|| true,
        )?;
        self.first = false;
        Ok(out)
    }

    /// A round in which the user edits `during` the pull, before the changes reach the config.
    fn sync_while_editing(
        &mut self,
        keyring: &Keyring,
        now: u64,
        during: impl FnOnce(&mut Config),
    ) -> Result<SyncReport, RoundError> {
        let started = self.start(keyring, now)?;
        during(&mut self.cfg);
        let changes = started
            .base
            .keep_edits(&mapper::items(&self.cfg), started.changes);
        mapper::apply(&mut self.cfg, &changes);
        let out = finish(
            &self.t,
            keyring,
            &self.file,
            started.pending,
            &self.cfg,
            now,
            &|| true,
        )?;
        self.first = false;
        Ok(out)
    }

    /// A round the app dies in: the pulled changes reach the config, the state is never saved.
    fn crash_after_apply(&mut self, keyring: &Keyring, now: u64) {
        let started = self.start(keyring, now).expect("the first phase");
        mapper::apply(&mut self.cfg, &started.changes);
        drop(started.pending);
    }

    fn file_path(&self) -> std::path::PathBuf {
        self._dir
            .path()
            .join(crate::record_sync::state_file::STATE_FILE)
    }

    fn camera(&self, id: &str) -> Option<&CameraConfig> {
        self.cfg.camera.iter().find(|c| c.id.as_str() == id)
    }
}

fn cam(id: &str, name: &str) -> CameraConfig {
    let mut c = CameraConfig::new(
        DeviceId::new(id),
        name,
        ProviderId::new("lan"),
        PresetKey::new("generic"),
        "192.0.2.10",
    );
    c.group = "Outside".to_owned();
    c
}

fn setup() -> (Arc<MockSupabase>, Keyring, Device, Device) {
    let mock = Arc::new(MockSupabase::new());
    mock.set_now_ms(NOW);
    let keyring = Keyring::generate().expect("keyring");
    let a = Device::new(&mock);
    let b = Device::new(&mock);
    (mock, keyring, a, b)
}

#[test]
fn two_devices_converge() {
    let (_mock, keyring, mut a, mut b) = setup();
    a.cfg.camera.push(cam("lan:aa", "Front door"));
    a.cfg.ui.language = LanguagePref::Vi;
    let first = a.sync(&keyring, NOW).expect("a");
    assert_eq!(first.pushed, 2, "one camera and the prefs");

    // B starts empty; A's camera and prefs win because B has never edited anything.
    b.sync(&keyring, NOW + 1_000).expect("b");
    let got = b.camera("lan:aa").expect("camera arrived");
    assert_eq!(got.name, "Front door");
    assert!(
        got.needs_secret,
        "a camera from another PC asks for its password"
    );
    assert_eq!(b.cfg.ui.language, LanguagePref::Vi);

    // An edit on B comes back to A.
    b.cfg.camera[0].name = "Gate".to_owned();
    let out = b.sync(&keyring, NOW + 2_000).expect("b edit");
    assert_eq!(out.pushed, 1);
    let out = a.sync(&keyring, NOW + 3_000).expect("a pull");
    assert_eq!(out.pulled, 1);
    assert_eq!(a.camera("lan:aa").map(|c| c.name.as_str()), Some("Gate"));
    assert!(
        !a.cfg.camera[0].needs_secret,
        "A keeps its own password switch"
    );
    assert_eq!(
        mapper::items(&a.cfg)
            .into_iter()
            .map(|i| i.payload)
            .collect::<Vec<_>>(),
        mapper::items(&b.cfg)
            .into_iter()
            .map(|i| i.payload)
            .collect::<Vec<_>>(),
    );

    // Nothing left to do on either side.
    assert_eq!(
        a.sync(&keyring, NOW + 4_000).expect("a"),
        SyncReport::default()
    );
    assert_eq!(
        b.sync(&keyring, NOW + 5_000).expect("b"),
        SyncReport::default()
    );
}

#[test]
fn offline_edits_go_out_after_reconnecting() {
    let (mock, keyring, mut a, mut b) = setup();
    a.cfg.camera.push(cam("lan:aa", "Front door"));
    a.sync(&keyring, NOW).expect("a");
    b.sync(&keyring, NOW + 1_000).expect("b");

    a.cfg.camera[0].name = "Porch".to_owned();
    mock.offline_next();
    let err = a.sync(&keyring, NOW + 2_000).expect_err("offline");
    assert!(matches!(
        err,
        RoundError::Transport(TransportError::Offline)
    ));

    a.sync(&keyring, NOW + 3_000).expect("reconnected");
    b.sync(&keyring, NOW + 4_000).expect("b");
    assert_eq!(b.camera("lan:aa").map(|c| c.name.as_str()), Some("Porch"));
}

#[test]
fn a_delete_on_one_device_removes_the_camera_on_the_other() {
    let (mock, keyring, mut a, mut b) = setup();
    a.cfg.camera.push(cam("lan:aa", "Front door"));
    a.cfg.camera.push(cam("lan:bb", "Garden"));
    a.cfg.camera[1].host = "192.0.2.11".to_owned();
    a.sync(&keyring, NOW).expect("a");
    b.sync(&keyring, NOW + 1_000).expect("b");
    assert_eq!(b.cfg.camera.len(), 2);

    a.cfg.camera.retain(|c| c.id.as_str() != "lan:aa");
    a.sync(&keyring, NOW + 2_000).expect("a delete");
    b.sync(&keyring, NOW + 3_000).expect("b");
    assert!(b.camera("lan:aa").is_none());
    assert!(b.camera("lan:bb").is_some());
    let live = mock
        .records_of(MockSupabase::USER)
        .into_iter()
        .filter(|r| !r.deleted)
        .count();
    assert_eq!(
        live, 2,
        "one camera and the prefs stay live; the server keeps a tombstone"
    );
}

#[test]
fn a_failed_round_saves_nothing() {
    let (mock, keyring, mut a, _b) = setup();
    a.cfg.camera.push(cam("lan:aa", "Front door"));
    mock.offline_next();
    assert!(a.sync(&keyring, NOW).is_err());
    assert_eq!(a.file.load(MockSupabase::USER).expect("load"), None);
    assert!(mock.records_of(MockSupabase::USER).is_empty());
}

#[test]
fn payloads_reach_the_server_sealed() {
    let (mock, keyring, mut a, _b) = setup();
    a.cfg.camera.push(cam("lan:aa", "Front door"));
    a.sync(&keyring, NOW).expect("a");
    for row in mock.records_of(MockSupabase::USER) {
        let env = String::from_utf8_lossy(row.envelope.as_deref().unwrap_or_default()).into_owned();
        for plain in ["Front door", "192.0.2.10", "lan:aa", "Outside"] {
            assert!(!env.contains(plain), "{plain} visible to the server");
        }
    }
}

#[test]
fn a_damaged_state_file_fails_the_round_instead_of_starting_blank() {
    let (mock, keyring, mut a, _b) = setup();
    a.cfg.camera.push(cam("lan:aa", "Front door"));
    a.sync(&keyring, NOW).expect("a");
    let path = a.file_path();
    std::fs::write(&path, b"{oops").expect("damage");

    let err = a.sync(&keyring, NOW + 1_000).expect_err("damaged state");
    assert!(matches!(err, RoundError::Load(_)), "{err:?}");
    let rows = mock.records_of(MockSupabase::USER);
    assert_eq!(
        rows.len(),
        2,
        "nothing was pushed or re-created from a blank state"
    );
    assert!(
        !path.exists(),
        "the damaged file is set aside, not overwritten"
    );

    // The set-aside file is out of the way: the next round starts fresh without deletes.
    a.sync(&keyring, NOW + 2_000).expect("fresh start");
    assert!(a.camera("lan:aa").is_some());
}

#[test]
fn a_stop_before_applying_pulls_again() {
    let (_mock, keyring, mut a, mut b) = setup();
    a.cfg.camera.push(cam("lan:aa", "Front door"));
    a.sync(&keyring, NOW).expect("a");
    b.sync(&keyring, NOW + 1_000).expect("b");
    a.cfg.camera[0].name = "Porch".to_owned();
    a.sync(&keyring, NOW + 2_000).expect("a edit");

    // B pulled but the app stopped before the changes reached its config.
    drop(b.start(&keyring, NOW + 3_000).expect("first phase").pending);
    assert_eq!(
        b.camera("lan:aa").map(|c| c.name.as_str()),
        Some("Front door")
    );

    let out = b.sync(&keyring, NOW + 4_000).expect("b restart");
    assert_eq!(out.pushed, 0);
    assert_eq!(b.camera("lan:aa").map(|c| c.name.as_str()), Some("Porch"));
}

#[test]
fn an_edit_after_a_crash_in_the_gap_is_still_an_edit() {
    let (_mock, keyring, mut a, mut b) = setup();
    a.cfg.camera.push(cam("lan:aa", "Front door"));
    a.sync(&keyring, NOW).expect("a");
    b.sync(&keyring, NOW + 1_000).expect("b");
    a.cfg.camera[0].name = "Porch".to_owned();
    a.sync(&keyring, NOW + 2_000).expect("a edit");

    b.crash_after_apply(&keyring, NOW + 3_000);
    b.cfg.camera[0].name = "Mine".to_owned();
    let out = b.sync(&keyring, NOW + 4_000).expect("b restart");
    assert_eq!(out.pushed, 1, "the user's own edit goes out");
    a.sync(&keyring, NOW + 5_000).expect("a");
    assert_eq!(a.camera("lan:aa").map(|c| c.name.as_str()), Some("Mine"));
}

#[test]
fn a_crash_after_applying_does_not_turn_pulled_data_into_a_local_edit() {
    let (mock, keyring, mut a, mut b) = setup();
    let mut c = Device::new(&mock);
    a.cfg.camera.push(cam("lan:aa", "Front door"));
    a.sync(&keyring, NOW).expect("a");
    b.sync(&keyring, NOW + 1_000).expect("b");
    c.sync(&keyring, NOW + 1_500).expect("c");

    a.cfg.camera[0].name = "Porch".to_owned();
    a.sync(&keyring, NOW + 2_000).expect("a edit");

    // B pulls and applies A's edit, then the app dies before the state is saved.
    b.crash_after_apply(&keyring, NOW + 3_000);
    assert_eq!(b.camera("lan:aa").map(|c| c.name.as_str()), Some("Porch"));

    // Meanwhile a third PC makes a newer edit.
    c.sync(&keyring, NOW + 3_500).expect("c pull");
    c.cfg.camera[0].name = "Gate".to_owned();
    assert_eq!(c.sync(&keyring, NOW + 4_000).expect("c edit").pushed, 1);

    // B starts again. The applied "Porch" is the remote's, not B's edit: nothing goes out, and
    // the newer "Gate" is pulled instead of being overwritten.
    let out = b.sync(&keyring, NOW + 5_000).expect("b restart");
    assert_eq!(out.pushed, 0, "pulled data was pushed back as a local edit");
    assert_eq!(b.camera("lan:aa").map(|c| c.name.as_str()), Some("Gate"));
    c.sync(&keyring, NOW + 6_000).expect("c");
    assert_eq!(c.camera("lan:aa").map(|c| c.name.as_str()), Some("Gate"));
}

/// Two devices holding `lan:aa` ("Front door") and `lan:bb` ("Garden"), in step.
fn paired() -> (Keyring, Device, Device) {
    let (_mock, keyring, mut a, mut b) = setup();
    a.cfg.camera.push(cam("lan:aa", "Front door"));
    let mut garden = cam("lan:bb", "Garden");
    garden.host = "192.0.2.11".to_owned();
    a.cfg.camera.push(garden);
    a.sync(&keyring, NOW).expect("a");
    b.sync(&keyring, NOW + 1_000).expect("b");
    (keyring, a, b)
}

fn rename(cfg: &mut Config, id: &str, name: &str) {
    for c in cfg.camera.iter_mut().filter(|c| c.id.as_str() == id) {
        name.clone_into(&mut c.name);
    }
}

#[test]
fn an_edit_made_while_the_pull_runs_is_pushed_not_overwritten() {
    let (keyring, mut a, mut b) = paired();
    rename(&mut a.cfg, "lan:aa", "Porch");
    a.sync(&keyring, NOW + 2_000).expect("a edit");

    let out = b
        .sync_while_editing(&keyring, NOW + 3_000, |cfg| rename(cfg, "lan:aa", "Mine"))
        .expect("b");
    assert_eq!(out.pushed, 1, "the edit is still a local edit");
    assert_eq!(b.camera("lan:aa").map(|c| c.name.as_str()), Some("Mine"));
    a.sync(&keyring, NOW + 4_000).expect("a");
    assert_eq!(a.camera("lan:aa").map(|c| c.name.as_str()), Some("Mine"));
}

#[test]
fn a_delete_made_while_the_pull_runs_is_pushed_not_undone() {
    let (keyring, mut a, mut b) = paired();
    rename(&mut a.cfg, "lan:aa", "Porch");
    a.sync(&keyring, NOW + 2_000).expect("a edit");

    let out = b
        .sync_while_editing(&keyring, NOW + 3_000, |cfg| {
            cfg.camera.retain(|c| c.id.as_str() != "lan:aa");
        })
        .expect("b");
    assert_eq!(out.pushed, 1, "the delete goes out");
    assert!(b.camera("lan:aa").is_none());
    a.sync(&keyring, NOW + 4_000).expect("a");
    assert!(a.camera("lan:aa").is_none());
}

#[test]
fn an_edit_while_the_pull_runs_beats_a_remote_delete() {
    let (keyring, mut a, mut b) = paired();
    a.cfg.camera.retain(|c| c.id.as_str() != "lan:aa");
    a.sync(&keyring, NOW + 2_000).expect("a delete");

    let out = b
        .sync_while_editing(&keyring, NOW + 3_000, |cfg| rename(cfg, "lan:aa", "Mine"))
        .expect("b");
    assert_eq!(out.pushed, 1, "the camera comes back with the edit");
    assert_eq!(b.camera("lan:aa").map(|c| c.name.as_str()), Some("Mine"));
    a.sync(&keyring, NOW + 4_000).expect("a");
    assert_eq!(a.camera("lan:aa").map(|c| c.name.as_str()), Some("Mine"));
}

#[test]
fn only_the_item_edited_during_the_pull_is_kept() {
    let (keyring, mut a, mut b) = paired();
    rename(&mut a.cfg, "lan:aa", "Porch");
    rename(&mut a.cfg, "lan:bb", "Yard");
    a.sync(&keyring, NOW + 2_000).expect("a edit");

    let out = b
        .sync_while_editing(&keyring, NOW + 3_000, |cfg| rename(cfg, "lan:aa", "Mine"))
        .expect("b");
    assert_eq!(out.pushed, 1);
    assert_eq!(
        out.pulled, 2,
        "the plan is unchanged; the guard acts on apply"
    );
    assert_eq!(b.camera("lan:aa").map(|c| c.name.as_str()), Some("Mine"));
    assert_eq!(b.camera("lan:bb").map(|c| c.name.as_str()), Some("Yard"));
}

#[test]
fn after_a_crash_only_the_item_edited_since_is_a_local_edit() {
    let (mock, keyring, mut a, mut b) = setup();
    let mut c = Device::new(&mock);
    a.cfg.camera.push(cam("lan:aa", "Front door"));
    let mut garden = cam("lan:bb", "Garden");
    garden.host = "192.0.2.11".to_owned();
    a.cfg.camera.push(garden);
    a.sync(&keyring, NOW).expect("a");
    b.sync(&keyring, NOW + 1_000).expect("b");
    c.sync(&keyring, NOW + 1_500).expect("c");

    rename(&mut a.cfg, "lan:aa", "Porch");
    rename(&mut a.cfg, "lan:bb", "Yard");
    a.sync(&keyring, NOW + 2_000).expect("a edit");

    // B applies both edits and dies before saving; then its user renames one camera.
    b.crash_after_apply(&keyring, NOW + 3_000);
    rename(&mut b.cfg, "lan:aa", "Mine");

    // Meanwhile a third PC renames the other one.
    c.sync(&keyring, NOW + 3_500).expect("c pull");
    rename(&mut c.cfg, "lan:bb", "Gate");
    assert_eq!(c.sync(&keyring, NOW + 4_000).expect("c edit").pushed, 1);

    // Only B's own edit goes out; the untouched pulled camera takes the newer remote name.
    let out = b.sync(&keyring, NOW + 5_000).expect("b restart");
    assert_eq!(out.pushed, 1, "only the edited camera is a local edit");
    assert_eq!(b.camera("lan:aa").map(|c| c.name.as_str()), Some("Mine"));
    assert_eq!(b.camera("lan:bb").map(|c| c.name.as_str()), Some("Gate"));
    c.sync(&keyring, NOW + 6_000).expect("c");
    assert_eq!(c.camera("lan:aa").map(|c| c.name.as_str()), Some("Mine"));
    assert_eq!(c.camera("lan:bb").map(|c| c.name.as_str()), Some("Gate"));
}

/// Passwords never sync, so a camera pulled to a new PC is counted until its password is typed.
#[test]
fn a_round_counts_the_pulled_cameras_that_need_a_password() {
    let (_mock, keyring, mut a, mut b) = setup();
    a.cfg.camera.push(cam("lan:aa", "Front door"));
    let mut yard = cam("lan:bb", "Yard");
    yard.host = "192.0.2.11".to_owned();
    a.cfg.camera.push(yard);
    a.sync(&keyring, NOW).expect("a");

    let out = b.sync(&keyring, NOW + 1_000).expect("b");
    assert_eq!(out.need_password, 2, "both cameras ask for their password");

    // A rename keeps A's own password switch: nothing new to unlock there.
    b.cfg.camera[0].name = "Gate".to_owned();
    b.sync(&keyring, NOW + 2_000).expect("b edit");
    let out = a.sync(&keyring, NOW + 3_000).expect("a pull");
    assert_eq!(out.pulled, 1);
    assert_eq!(out.need_password, 0);
}
