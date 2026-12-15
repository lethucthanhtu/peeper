//! A kept cloud sign-in asks for a round soon; a store that refuses it is tried once more, then
//! reported. The values here are obviously fake.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use crate::state::{Banner, BannerKind};

use super::*;

/// A store that refuses the first `refusals` writes.
struct Refusing {
    inner: Arc<InMemorySecretStore>,
    refusals: AtomicUsize,
}

impl SecretStore for Refusing {
    fn get(&self, r: &CredentialRef) -> Result<SecretString, SecretError> {
        self.inner.get(r)
    }
    fn set(&self, r: &CredentialRef, s: &SecretString) -> Result<(), SecretError> {
        let left = self.refusals.load(Ordering::Acquire);
        if left > 0 {
            self.refusals.store(left - 1, Ordering::Release);
            return Err(SecretError::Unavailable("refused".into()));
        }
        self.inner.set(r, s)
    }
    fn delete(&self, r: &CredentialRef) -> Result<(), SecretError> {
        self.inner.delete(r)
    }
}

/// Completes an EZVIZ sign-in of "acc-1" whose fields are kept in `store`; returns what the
/// app was told.
fn complete(f: &Fixture, store: Arc<dyn SecretStore>) -> Vec<Msg> {
    let maps = LoginMaps::of(&f.rt);
    let (n, rx) = notifier();
    let fields = typed(&[("account", "fake-user"), ("password", PASSWORD)]);
    let c = Capture { store, fields };
    finish_submit(&maps, "ezviz", Some(c), Ok(done("acc-1")), &n);
    rx.try_iter().collect()
}

fn soon(msgs: &[Msg]) -> bool {
    msgs.iter().any(|m| matches!(m, Msg::SyncSoon))
}

fn warned(msgs: &[Msg]) -> bool {
    let warning = |m: &Msg| {
        matches!(
            m,
            Msg::Banner(Banner {
                kind: BannerKind::Warning,
                ..
            })
        )
    };
    msgs.iter().any(warning)
}

#[test]
fn a_kept_sign_in_asks_for_a_round_soon() {
    let f = fixture(true);
    let msgs = complete(&f, f.mem.clone());
    assert!(soon(&msgs));
    assert!(!warned(&msgs));
}

#[test]
fn a_store_that_refused_once_is_tried_again() {
    let f = fixture(true);
    let refusing = Refusing {
        inner: f.mem.clone(),
        refusals: AtomicUsize::new(1),
    };
    let msgs = complete(&f, Arc::new(refusing));
    assert_eq!(
        get(&f, "ezviz", "acc-1", "password").as_deref(),
        Some(PASSWORD)
    );
    assert!(soon(&msgs));
    assert!(!warned(&msgs));
}

#[test]
fn a_store_that_keeps_refusing_is_reported() {
    let f = fixture(true);
    f.mem.set_unavailable(true);
    let msgs = complete(&f, f.mem.clone());
    assert!(warned(&msgs), "the user learns it did not sync");
    assert!(!soon(&msgs));
}

#[test]
fn a_saved_verification_code_asks_for_a_round_soon() {
    let (n, rx) = notifier();
    device_key_saved(&n);
    assert!(soon(&rx.try_iter().collect::<Vec<_>>()));
}

#[test]
fn a_sign_out_asks_for_a_round_soon() {
    let f = fixture(true);
    let (n, rx) = notifier();
    on_account_op(&f.rt, &n, "ezviz", "acc-1", AccountOp::Logout);
    assert!(soon(&rx.try_iter().collect::<Vec<_>>()));
}

/// Refuses to set the `at` ref; once it did, with `stuck`, every later set too. Deletes pass.
struct Faulty {
    inner: Arc<InMemorySecretStore>,
    at: CredentialRef,
    stuck: bool,
    tripped: AtomicBool,
}

impl SecretStore for Faulty {
    fn get(&self, r: &CredentialRef) -> Result<SecretString, SecretError> {
        self.inner.get(r)
    }
    fn set(&self, r: &CredentialRef, s: &SecretString) -> Result<(), SecretError> {
        let hit = *r == self.at || (self.stuck && self.tripped.load(Ordering::Acquire));
        if hit {
            self.tripped.store(true, Ordering::Release);
            return Err(SecretError::Unavailable("refused".into()));
        }
        self.inner.set(r, s)
    }
    fn delete(&self, r: &CredentialRef) -> Result<(), SecretError> {
        self.inner.delete(r)
    }
}

/// An EZVIZ sign-in of "acc-1" kept before, whole, and a store that refuses its password.
fn old_sign_in(f: &Fixture, stuck: bool) -> Arc<dyn SecretStore> {
    for (name, value) in [("account", "OLD-USER"), ("password", "OLD-PASS")] {
        let at = login_ref("ezviz", "acc-1", name);
        f.mem.set(&at, &SecretString::from(value)).expect("seed");
    }
    Arc::new(Faulty {
        inner: f.mem.clone(),
        at: login_ref("ezviz", "acc-1", "password"),
        stuck,
        tripped: AtomicBool::new(false),
    })
}

fn stored(f: &Fixture) -> Vec<Option<String>> {
    let fields = ["account", "password", "region"];
    fields.map(|name| get(f, "ezviz", "acc-1", name)).to_vec()
}

#[test]
fn a_refused_field_puts_the_fields_before_it_back() {
    let f = fixture(true);
    let store = old_sign_in(&f, false);
    let before = stored(&f);
    let msgs = complete(&f, store);
    assert_eq!(stored(&f), before, "no mix of the old and new sign-in");
    assert!(warned(&msgs));
    assert!(!soon(&msgs));
}

#[test]
fn a_sign_in_that_cannot_be_put_back_is_forgotten() {
    let f = fixture(true);
    let store = old_sign_in(&f, true);
    let msgs = complete(&f, store);
    assert_eq!(stored(&f), [None, None, None], "a mix never syncs");
    assert!(warned(&msgs));
}
