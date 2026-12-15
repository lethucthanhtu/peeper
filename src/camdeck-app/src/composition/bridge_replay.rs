//! The automatic sign-in of a bridge account pulled from another device (ADR-0083).
//!
//! After each record round, every pulled sign-in whose account is not signed in here yet (absent,
//! or listed without credentials as an ADR-0084 shell) is tried: the bridge is turned on if it is
//! off, a sign-in starts and the pulled fields are submitted. The stage is saved before each
//! request. A sign-in is found again from the stored shell accounts and values, so one pulled
//! before the app closed still runs. A passing fault is tried again after a wait, a few times;
//! when the vendor asks for a code the bridges dialog opens on that step; after any other failure
//! the dialog opens and its Sign in button fills the fields in. Values are never logged.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use camdeck_bridge::host::LoginStep;
use camdeck_config::model::Config;
use camdeck_config::paths::DataDir;
use camdeck_core::secret::{SecretError, SecretStore};
use camdeck_core::sync::lock;
use camdeck_core::traits::ProviderHealth;
use secrecy::{ExposeSecret, SecretString};

use super::Runtime;
use super::runtime::{LoginMaps, Notifier, on_login_step};
use crate::i18n;
use crate::i18n::sync_passwords as words;
use crate::record_sync::bridge_login::{PulledLogin, allowed_fields, login_ref, signed_in_here};
use crate::state::{AppState, BannerKind, Msg};
use crate::ui::bridges::replay::{Entry, Ledger, Stage, now, region_ok, stored_values};

#[path = "bridge_replay_sign_in.rs"]
mod sign_in;
pub(super) use sign_in::{Outcome, SignIn, sign_in_once};

/// How long a bridge that was just turned on may take to get ready.
const READY_WAIT: Duration = Duration::from_secs(60);

/// What one round does with one pulled sign-in.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Action {
    /// Nothing now: a sign-in of this bridge is in progress, or this one is not due.
    Wait,
    /// Turn the bridge on (or start it again when it is on without a provider); the sign-in runs
    /// in a later round.
    Enable,
    /// The bridge could not be turned on or was turned off again: stop without a word.
    Drop,
    /// The bridge is on but has no provider: a failed try.
    Fail,
    /// Sign in now.
    SignIn,
}

/// Decides the next action for a pulled sign-in.
pub(super) fn plan(stage: Stage, enabled: bool, has_provider: bool, busy: bool) -> Action {
    match (stage, enabled, has_provider) {
        _ if busy => Action::Wait,
        (Stage::InProgress | Stage::NeedsCode | Stage::GaveUp | Stage::Done, ..) => Action::Wait,
        (Stage::Waiting, false, _) | (Stage::Waiting, true, false) => Action::Enable,
        (Stage::Enabling | Stage::Failed, false, _) => Action::Drop,
        (_, true, false) => Action::Fail,
        (_, true, true) => Action::SignIn,
    }
}

/// Whether replay may run: passwords sync on and the device is signed in to its account.
pub(super) fn allowed(state: &AppState) -> bool {
    state.settings.sync_passwords && !state.settings.cloud_off && state.sync.account.is_some()
}

/// Bridges with a replay sign-in in flight, per runtime. The entry goes when the job ends.
static IN_FLIGHT: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(Default::default);

/// Holds a bridge in [`IN_FLIGHT`] until dropped.
struct Flight(String);

impl Flight {
    fn key(rt: &Runtime, bridge: &str) -> String {
        format!("{:p}/{bridge}", Arc::as_ptr(&rt.logins))
    }

    fn busy(rt: &Runtime, bridge: &str) -> bool {
        lock(&IN_FLIGHT).contains(&Self::key(rt, bridge))
    }

    fn take(rt: &Runtime, bridge: &str) -> Flight {
        let key = Self::key(rt, bridge);
        lock(&IN_FLIGHT).insert(key.clone());
        Flight(key)
    }
}

impl Drop for Flight {
    fn drop(&mut self) {
        lock(&IN_FLIGHT).remove(&self.0);
    }
}

/// What a round asks for once the ledger is saved.
enum Then {
    Enable(String),
    Fail(String),
    Job(Entry, HashMap<String, SecretString>),
}

/// Runs after each record round, on the UI thread. Nothing is sent before the new stages are
/// saved: an unreadable or unwritable ledger stops the round.
pub(super) fn after_round(state: &AppState, rt: &Runtime) {
    if !allowed(state) {
        return;
    }
    let dir = rt.data_dir();
    let held = Ledger::lock();
    let Some(mut ledger) = Ledger::load(dir) else {
        return;
    };
    let before = ledger.clone();
    let cfg = state.to_config();
    // Bridges save new accounts to the file directly, so the state may not list them yet.
    let disk = rt.config.load_config().value;
    let store = &*rt.store;
    // Only for an account listed here: a login pulled before its account is found again by
    // `shells` once the account arrives.
    let listed = |p: &PulledLogin| {
        [&cfg, &disk]
            .iter()
            .any(|c| lists(c, &p.bridge, &p.account))
    };
    let pending: Vec<PulledLogin> = (rt.records.pending_replays(&cfg).into_iter())
        .filter(listed)
        .collect();
    ledger.merge(&pending);
    ledger.merge(&shells(store, [&cfg, &disk]));
    if ledger.entries.is_empty() {
        return;
    }
    let has = |e: &Entry| {
        [&cfg, &disk]
            .iter()
            .any(|c| signed_in_here(c, &e.bridge, &e.account))
    };
    // A store fault hides pulled values: the one-time reset then runs again next round.
    let fault = std::cell::Cell::new(false);
    let pulled = |e: &Entry| match stored_values(store, &e.bridge, &e.account) {
        Ok(v) => !v.is_empty(),
        Err(_) => {
            fault.set(true);
            false
        }
    };
    let reopened = ledger.reopen_shells(|e| !has(e) && pulled(e));
    if fault.get() {
        ledger.shells_checked = false;
    }
    if reopened > 0 {
        tracing::info!(
            reopened,
            "synced cloud sign-in: offered again for accounts never signed in"
        );
    }
    let now = now();
    let mut then = Vec::new();
    for e in &mut ledger.entries {
        if has(e) {
            e.stage = Stage::Done;
        } else if e.stale(now, Flight::busy(rt, &e.bridge)) {
            tracing::info!(
                bridge = e.bridge.as_str(),
                "synced cloud sign-in: an interrupted try counts as failed"
            );
            e.fail(now, false);
            if e.stage == Stage::GaveUp {
                then.push(Then::Fail(e.bridge.clone()));
            }
        }
    }
    // A sign-in whose values were removed is forgotten; a store fault keeps it.
    ledger.retain(|e| {
        !matches!(e.stage, Stage::Waiting | Stage::Enabling | Stage::Failed)
            || !stored_values(store, &e.bridge, &e.account).is_ok_and(|v| v.is_empty())
    });
    let mut seen = HashSet::new();
    for e in &mut ledger.entries {
        if !e.open(now) || !seen.insert(e.bridge.clone()) {
            continue;
        }
        let enabled = (state.settings.bridges.get(&e.bridge)).is_some_and(|b| b.enabled);
        let has_provider = rt.bridges.contains_key(&e.bridge);
        let busy = lock(&rt.logins).contains_key(&e.bridge) || Flight::busy(rt, &e.bridge);
        let action = plan(e.stage, enabled, has_provider, busy);
        tracing::info!(
            bridge = e.bridge.as_str(),
            ?action,
            "synced cloud sign-in: planned"
        );
        match action {
            Action::Wait => {}
            Action::Enable => {
                e.stage = Stage::Enabling;
                then.push(Then::Enable(e.bridge.clone()));
            }
            Action::Drop => e.give_up(),
            Action::Fail => {
                e.fail(now, true);
                if e.stage == Stage::GaveUp {
                    then.push(Then::Fail(e.bridge.clone()));
                }
            }
            Action::SignIn => match values(store, e) {
                Some(v) => {
                    e.start(now);
                    then.push(Then::Job(e.clone(), v));
                }
                None => {
                    e.give_up();
                    then.push(Then::Fail(e.bridge.clone()));
                }
            },
        }
    }
    warn_unplanned(rt, &ledger, |e| !has(e) && pulled(e));
    if ledger != before && !ledger.save(dir) {
        return;
    }
    drop(held);
    let n = rt.notifier();
    for t in then {
        match t {
            Then::Enable(bridge) => {
                tracing::info!(bridge = bridge.as_str(), "synced cloud sign-in: enable");
                n.send(Msg::BridgeEnable(bridge, true));
                n.send(Msg::SyncSoon);
            }
            Then::Fail(bridge) => failed(&n, &bridge),
            Then::Job(e, values) => spawn(rt, &n, e, values),
        }
    }
}

/// Whether `cfg` lists `account` under `bridge`, signed in or not.
fn lists(cfg: &Config, bridge: &str, account: &str) -> bool {
    (cfg.bridges.get(bridge)).is_some_and(|b| b.accounts.iter().any(|a| a.account_id == account))
}

/// The accounts listed in `cfgs` without credentials (ADR-0084 shells) whose pulled values are
/// stored here. A pulled sign-in is acknowledged before it is tried, so after a restart these
/// are the sign-ins still to run. One a local sign-out removed has no stored values left.
fn shells(store: &dyn SecretStore, cfgs: [&Config; 2]) -> Vec<PulledLogin> {
    let listed = cfgs.into_iter().flat_map(|c| {
        (c.bridges.iter()).flat_map(|(b, cfg)| cfg.accounts.iter().map(move |a| (b, a)))
    });
    let unsigned = listed.filter(|(b, a)| {
        a.credential_refs.is_empty() && !cfgs.iter().any(|c| signed_in_here(c, b, &a.account_id))
    });
    let mut out: Vec<PulledLogin> = Vec::new();
    for (bridge, a) in unsigned {
        let known = (out.iter()).any(|p| &p.bridge == bridge && p.account == a.account_id);
        if !known && stored_values(store, bridge, &a.account_id).is_ok_and(|v| !v.is_empty()) {
            out.push(PulledLogin {
                bridge: bridge.clone(),
                account: a.account_id.clone(),
                label: String::new(),
            });
        }
    }
    out
}

/// Bridges already warned about this run, so a stuck sign-in is logged once and not every round.
static WARNED: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(Default::default);

/// Warns, once per bridge and run, about an ended entry whose account is still
/// `unsigned`: a pulled sign-in sits in the store, but nothing will try it.
fn warn_unplanned(rt: &Runtime, ledger: &Ledger, unsigned: impl Fn(&Entry) -> bool) {
    let ended = |e: &Entry| matches!(e.stage, Stage::Done | Stage::GaveUp | Stage::NeedsCode);
    let stuck = (ledger.entries.iter()).filter(|e| ended(e) && unsigned(e));
    for e in stuck {
        if lock(&WARNED).insert(Flight::key(rt, &e.bridge)) {
            tracing::warn!(
                bridge = e.bridge.as_str(),
                "synced cloud sign-in: stored but no replay planned"
            );
        }
    }
}

/// "Delete synced data": forgets the pulled sign-ins of this device, also those of accounts it
/// never set up, and empties the list. Runs before the record state is dropped.
pub(super) fn forget(rt: &Runtime) {
    let cfg = rt.config.load_config().value;
    let pulled = rt.records.pending_replays(&cfg).into_iter();
    let mut ids: Vec<_> = pulled.map(|p| (p.bridge, p.account)).collect();
    let listed = Ledger::load(rt.data_dir()).unwrap_or_default().entries;
    ids.extend(listed.into_iter().map(|e| (e.bridge, e.account)));
    for (bridge, account) in &ids {
        for field in allowed_fields(bridge) {
            let gone = rt.store.delete(&login_ref(bridge, account, field));
            if matches!(gone, Err(e) if e != SecretError::NotFound) {
                tracing::warn!("forgetting a pulled cloud sign-in failed");
            }
        }
    }
    let _held = Ledger::lock();
    Ledger::default().save(rt.data_dir());
}

/// Runs the sign-in of `e` once its provider is ready and saves how it ended.
fn spawn(rt: &Runtime, n: &Notifier, e: Entry, values: HashMap<String, SecretString>) {
    let (bridge, account, dir) = (e.bridge, e.account, rt.data_dir().clone());
    let Some(b) = rt.bridges.get(&bridge) else {
        Ledger::update(&dir, &bridge, &account, Entry::give_up);
        return failed(n, &bridge);
    };
    let (provider, mut health) = (b.provider.clone(), b.health.clone());
    let (n, maps, flight) = (n.clone(), LoginMaps::of(rt), Flight::take(rt, &bridge));
    let span = tracing::info_span!("bridge_replay", bridge = bridge.as_str());
    rt.handle.spawn(tracing::Instrument::instrument(
        async move {
            let _flight = flight;
            let wait = health.wait_for(|h| *h == ProviderHealth::Running);
            let ready = matches!(tokio::time::timeout(READY_WAIT, wait).await, Ok(Ok(_)));
            let outcome = match ready {
                true => sign_in_once(&*provider, values).await,
                false => {
                    tracing::info!(code = "not_ready", "synced cloud sign-in: settled error");
                    Outcome::Failed { retry: true }
                }
            };
            // The user started a sign-in of their own meanwhile: leave their dialog alone. The
            // Sign in button still fills the values in.
            if let Outcome::Verify(LoginStep::UserInput { login_id, .. }) = &outcome
                && lock(&maps.pending).contains_key(&bridge)
            {
                Ledger::update(&dir, &bridge, &account, Entry::give_up);
                return provider.cancel(login_id).await;
            }
            report(outcome, &maps, &dir, &bridge, &account, &n);
        },
        span,
    ));
}

/// The stored values of `e`, or `None` when they cannot be sent: a field is missing or the
/// region is not one of the fixed vendor hosts.
fn values(store: &dyn SecretStore, e: &Entry) -> Option<HashMap<String, SecretString>> {
    let mut v = stored_values(store, &e.bridge, &e.account).ok()?;
    let region = v
        .entry("region".to_owned())
        .or_insert_with(|| SecretString::from(""));
    let region_needed = allowed_fields(&e.bridge).contains(&"region");
    if region_needed && !region_ok(&e.bridge, region.expose_secret()) {
        return None;
    }
    if !region_needed {
        v.remove("region");
    }
    let complete = (allowed_fields(&e.bridge).iter()).all(|f| v.contains_key(*f));
    complete.then_some(v)
}

/// Saves how the sign-in of `account` ended and tells the user. Only a vendor's request for a
/// code waits for one; a passing fault is tried again later and is told about only when no try
/// is left.
fn report(
    outcome: Outcome,
    maps: &LoginMaps,
    dir: &DataDir,
    bridge: &str,
    account: &str,
    n: &Notifier,
) {
    let save = |f: &dyn Fn(&mut Entry)| Ledger::update(dir, bridge, account, f);
    match outcome {
        Outcome::Done => {
            save(&|e| e.stage = Stage::Done);
            n.banner(BannerKind::Success, i18n::login_done(bridge));
        }
        Outcome::Verify(step) => {
            save(&|e| e.stage = Stage::NeedsCode);
            on_login_step(maps, bridge, None, Ok(step), n);
            n.send(Msg::OpenBridge(bridge.to_owned()));
            n.banner(BannerKind::Warning, words::replay_verify());
        }
        Outcome::Failed { retry: true } => {
            if save(&|e| e.fail(now(), true)) == Some(Stage::GaveUp) {
                failed(n, bridge);
            } else {
                tracing::info!(bridge, "a synced cloud sign-in will be tried again later");
            }
        }
        Outcome::Failed { retry: false } => {
            save(&Entry::give_up);
            failed(n, bridge);
        }
    }
}

fn failed(n: &Notifier, bridge: &str) {
    tracing::info!(bridge, "a synced cloud sign-in did not finish");
    n.send(Msg::OpenBridge(bridge.to_owned()));
    n.banner(BannerKind::Warning, words::replay_failed());
}

#[cfg(test)]
#[path = "bridge_replay_tests.rs"]
mod tests;
