//! Camera passwords between two PCs (ADR-0081), end to end over the mock backend. The passwords
//! here are obviously fake.

use camdeck_core::ids::CredentialRef;
use secrecy::ExposeSecret as _;

use super::*;

const FAKE: &str = "fake-password-1";

/// A stores `password` for its camera "lan:aa".
fn type_password(pc: &Pc, password: &str) {
    pc.passwords
        .set(&CredentialRef::lan("aa"), &SecretString::from(password))
        .expect("set");
}

fn stored(pc: &Pc) -> Option<String> {
    let s = pc.passwords.get(&CredentialRef::lan("aa")).ok()?;
    Some(s.expose_secret().to_owned())
}

/// A round the way the app ends it: a camera whose password came in stops asking for one.
fn sync(pc: &mut Pc) -> SyncReport {
    let report = pc.round().expect("round");
    for c in &mut pc.cfg.camera {
        c.needs_secret &= !report.passwords.iter().any(|id| id == c.id.as_str());
    }
    report
}

fn secret_rows(mock: &MockSupabase) -> Vec<Row> {
    let rows = mock.records_of(MockSupabase::USER);
    rows.into_iter().filter(|r| r.kind == "secret").collect()
}

/// A second PC, ready to read the records of `mode`'s account.
fn second_pc(mock: &Arc<MockSupabase>, mode: EscrowMode, code: &RecoveryText) -> Pc {
    let b = pc(mock);
    if mode == EscrowMode::Strict {
        assert!(b.keys.prepare(&account()).is_ok());
        let typed = SecretString::from(code.reveal().to_owned());
        assert_eq!(
            b.keys.act(&account(), &KeyAction::Recover(typed)),
            Ok(KeyDone::Recovered)
        );
    }
    assert_eq!(b.keys.prepare(&account()), Ok(KeyOutcome::Ready));
    b
}

#[test]
fn a_password_reaches_the_second_pc_on_easy_and_on_strict() {
    for mode in [EscrowMode::Easy, EscrowMode::Strict] {
        let mock = Arc::new(MockSupabase::new());
        let (mut a, code) = first_pc(&mock, mode);
        type_password(&a, FAKE);
        assert_eq!(sync(&mut a).pushed, 1, "{mode:?}: only the password is new");
        let rows = secret_rows(&mock);
        assert_eq!(rows.len(), 1);
        let sealed = rows[0].envelope.as_deref().expect("sealed");
        assert!(!sealed.windows(FAKE.len()).any(|w| w == FAKE.as_bytes()));

        let mut b = second_pc(&mock, mode, &code);
        let report = sync(&mut b);
        assert_eq!(report.passwords, ["lan:aa"], "{mode:?}");
        assert_eq!(stored(&b).as_deref(), Some(FAKE));
        assert_eq!(b.need_password(), 1, "{mode:?}: lan:bb has none anywhere");
        assert!(!format!("{report:?}").contains(FAKE));
        assert_eq!(sync(&mut b).pushed, 0, "{mode:?}: B echoes nothing back");
    }
}

#[test]
fn a_password_changed_on_a_reaches_b() {
    let mock = Arc::new(MockSupabase::new());
    let (mut a, code) = first_pc(&mock, EscrowMode::Easy);
    type_password(&a, FAKE);
    sync(&mut a);
    let mut b = second_pc(&mock, EscrowMode::Easy, &code);
    sync(&mut b);
    type_password(&a, "fake-password-2");
    assert_eq!(sync(&mut a).pushed, 1);
    assert_eq!(sync(&mut b).passwords, ["lan:aa"]);
    assert_eq!(stored(&b).as_deref(), Some("fake-password-2"));
}

#[test]
fn a_camera_with_another_login_on_b_does_not_take_the_password() {
    let mock = Arc::new(MockSupabase::new());
    let (mut a, code) = first_pc(&mock, EscrowMode::Easy);
    let mut b = second_pc(&mock, EscrowMode::Easy, &code);
    b.cfg.sync.sync_passwords = false;
    sync(&mut b);
    type_password(&a, FAKE);
    sync(&mut a);
    // B points its camera at another login, then lets passwords sync in the same round.
    b.cfg.camera[0].username = Some("someone-else".into());
    b.cfg.sync.sync_passwords = true;
    assert!(sync(&mut b).passwords.is_empty());
    assert_eq!(stored(&b), None);
}

#[test]
fn with_the_switch_off_nothing_is_pushed_and_nothing_is_deleted() {
    let mock = Arc::new(MockSupabase::new());
    let (mut a, code) = first_pc(&mock, EscrowMode::Easy);
    a.cfg.sync.sync_passwords = false;
    type_password(&a, FAKE);
    assert_eq!(sync(&mut a).pushed, 0);
    assert!(secret_rows(&mock).is_empty());

    a.cfg.sync.sync_passwords = true;
    sync(&mut a);
    let mut b = second_pc(&mock, EscrowMode::Easy, &code);
    b.cfg.sync.sync_passwords = false;
    assert!(sync(&mut b).passwords.is_empty());
    assert_eq!(
        stored(&b),
        None,
        "B does not take it while its switch is off"
    );
    a.cfg.sync.sync_passwords = false;
    sync(&mut a);
    assert!(secret_rows(&mock).iter().all(|r| !r.deleted));
    assert_eq!(stored(&a).as_deref(), Some(FAKE));
}

#[test]
fn a_build_without_passwords_skips_their_rows() {
    let mock = Arc::new(MockSupabase::new());
    let (mut a, code) = first_pc(&mock, EscrowMode::Easy);
    type_password(&a, FAKE);
    sync(&mut a);
    // Records without a password store pull and push only the kinds an older build knows.
    let mut b = second_pc(&mock, EscrowMode::Easy, &code);
    b.records = Records::with_clock(
        Arc::new(SupabaseRecords::new(b.sessions.clone())),
        b.keys.clone(),
        StateFile::in_home(b._dir.path()),
        Box::new(|| NOW),
    );
    let report = sync(&mut b);
    assert_eq!((report.unreadable, report.pushed), (0, 0));
    assert_eq!(ids(&b.cfg), ["lan:aa", "lan:bb"]);
    assert_eq!(b.need_password(), 2);
    assert!(secret_rows(&mock).iter().all(|r| !r.deleted));
}

#[test]
fn a_password_typed_on_b_while_its_pull_runs_goes_out() {
    let mock = Arc::new(MockSupabase::new());
    let (mut a, code) = first_pc(&mock, EscrowMode::Easy);
    type_password(&a, FAKE);
    sync(&mut a);
    let mut b = second_pc(&mock, EscrowMode::Easy, &code);
    sync(&mut b);
    type_password(&a, "fake-password-2");
    sync(&mut a);
    // B pulls A's new password, and the user types another one on B before the round ends.
    let (changes, base) = b.records.pull(&b.cfg).expect("pull");
    let kept = base.keep_edits(&mapper::items(&b.cfg), changes);
    mapper::apply(&mut b.cfg, &kept);
    type_password(&b, "fake-password-3");
    let report = b.records.push(&b.cfg).expect("push");
    assert!(report.passwords.is_empty(), "the typed one is kept");
    assert_eq!(report.pushed, 1, "and it goes out as the newer edit");
    assert_eq!(stored(&b).as_deref(), Some("fake-password-3"));
    sync(&mut a);
    assert_eq!(stored(&a).as_deref(), Some("fake-password-3"));
}

#[test]
fn a_password_stored_in_a_round_that_failed_is_reported_by_the_next_one() {
    let mock = Arc::new(MockSupabase::new());
    let (mut a, _) = first_pc(&mock, EscrowMode::Easy);
    type_password(&a, FAKE);
    sync(&mut a);
    let mut b = pc(&mock);
    assert_eq!(b.keys.prepare(&account()), Ok(KeyOutcome::Ready));
    let (changes, base) = b.records.pull(&b.cfg).expect("pull");
    let kept = base.keep_edits(&mapper::items(&b.cfg), changes);
    mapper::apply(&mut b.cfg, &kept);
    assert_eq!(
        b.need_password(),
        2,
        "both cameras arrive asking for a password"
    );
    b.cfg.camera[1].name = "Renamed on B".into(); // so the push has something to send
    mock.offline_next();
    assert!(
        b.records.push(&b.cfg).is_err(),
        "the round fails after the password is stored"
    );
    assert_eq!(stored(&b).as_deref(), Some(FAKE));
    sync(&mut b);
    assert_eq!(b.need_password(), 1, "the next round still clears lan:aa");
}
