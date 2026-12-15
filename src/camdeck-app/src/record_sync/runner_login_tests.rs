//! A cloud sign-in (ADR-0083) in the push digest, and an account an older version kept with only
//! its vendor token. The values here are obviously fake.

use camdeck_config::model::{AccountMeta, BridgeConfig};

use super::*;
use crate::record_sync::bridge_login::login_ref;

const ACCOUNT: &str = "acc-1";

/// `pc` holds one EZVIZ account the way 0.5.54 left it: in the config, with a vendor token only.
fn with_account(pc: &mut Pc) {
    pc.cfg.sync.sync_passwords = true;
    let account = AccountMeta {
        account_id: ACCOUNT.into(),
        display_name: None,
        credential_refs: vec!["fake-token-ref".into()],
    };
    let bridge = BridgeConfig {
        enabled: true,
        accounts: vec![account],
    };
    pc.cfg.bridges.insert("ezviz".into(), bridge);
}

/// The sign-in of the account is kept with `password`.
fn keep_sign_in(pc: &Pc, password: &str) {
    for (field, value) in [("account", "fake-user"), ("password", password)] {
        let r = login_ref("ezviz", ACCOUNT, field);
        pc.passwords
            .set(&r, &SecretString::from(value))
            .expect("set");
    }
}

#[test]
fn a_changed_cloud_sign_in_makes_the_next_round_push() {
    let mock = Arc::new(MockSupabase::new());
    let (mut a, _) = first_pc(&mock, EscrowMode::Easy);
    with_account(&mut a);
    keep_sign_in(&a, "FAKE-PASSWORD");
    a.round().expect("round");
    assert!(!a.records.dirty(&a.cfg));
    keep_sign_in(&a, "FAKE-PASSWORD-2");
    assert!(a.records.dirty(&a.cfg), "a new password must sync soon");
    assert_eq!(a.round().expect("round").pushed, 1, "only the sign-in");
}

#[test]
fn an_account_from_0_5_54_without_a_kept_sign_in_pushes_none() {
    let mock = Arc::new(MockSupabase::new());
    let (mut a, _) = first_pc(&mock, EscrowMode::Easy);
    with_account(&mut a);
    a.round().expect("round");
    let rows = mock.records_of(MockSupabase::USER);
    assert!(
        rows.iter().all(|r| r.kind != "secret"),
        "no partial sign-in"
    );
    assert!(!a.records.dirty(&a.cfg));
}
