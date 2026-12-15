//! The one automatic sign-in of a bridge account pulled from another device (ADR-0083).
//!
//! After each record round, every pulled sign-in whose account is not signed in here yet (absent,
//! or listed without credentials as an ADR-0084 shell) is tried once: the bridge is turned on if
//! it is off, a sign-in starts and the pulled fields are submitted once. When the vendor asks for
//! a code the bridges dialog opens on that step; after any other failure the dialog opens and its
//! Sign in button fills the fields in. Nothing is tried twice: the stage is saved before the first request. Values are never logged.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use camdeck_bridge::host::LoginStep;
use camdeck_core::secret::{SecretError, SecretStore};
use camdeck_core::sync::lock;
use camdeck_core::traits::ProviderHealth;
use secrecy::{ExposeSecret, SecretString};

use super::Runtime;
use super::runtime::{LoginMaps, Notifier, on_login_step};
use crate::i18n;
use crate::i18n::sync_passwords as words;
use crate::record_sync::bridge_login::{allowed_fields, login_ref, signed_in_here};
use crate::state::{AppState, BannerKind, Msg};
use crate::ui::bridges::replay::{Entry, Ledger, Stage, region_ok, stored_values};

#[path = "bridge_replay_sign_in.rs"]
mod sign_in;
pub(super) use sign_in::{Outcome, SignIn, sign_in_once};

/// How long a bridge that was just turned on may take to get ready.
const READY_WAIT: Duration = Duration::from_secs(60);

/// What one round does with one pulled sign-in.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Action {
    /// Nothing now: a sign-in of this bridge is in progress, or this one has ended.
    Wait,
    /// Turn the bridge on (or start it again when it is on without a provider); the sign-in runs
    /// in a later round.
    Enable,
    /// The bridge could not be turned on or was turned off again: stop without a word.
    Drop,
    /// The bridge is on but has no provider: stop and tell the user.
    Fail,
    /// Sign in now.
    SignIn,
}

/// Decides the next action for a pulled sign-in.
pub(super) fn plan(stage: Stage, enabled: bool, has_provider: bool, busy: bool) -> Action {
    match (stage, enabled, has_provider) {
        _ if busy => Action::Wait,
        (Stage::Tried | Stage::Done, ..) => Action::Wait,
        (Stage::Waiting, false, _) | (Stage::Waiting, true, false) => Action::Enable,
        (Stage::Enabling, false, _) => Action::Drop,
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
    let Some(mut ledger) = Ledger::load(dir) else {
        return;
    };
    let before = ledger.clone();
    let cfg = state.to_config();
    ledger.merge(&rt.records.pending_replays(&cfg));
    if ledger.entries.is_empty() {
        return;
    }
    // Bridges save new accounts to the file directly, so the state may not list them yet.
    let disk = rt.config.load_config().value;
    let has = |e: &Entry| {
        [&cfg, &disk]
            .iter()
            .any(|c| signed_in_here(c, &e.bridge, &e.account))
    };
    let store = &*rt.store;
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
    for e in &mut ledger.entries {
        if has(e) {
            e.stage = Stage::Done;
        }
    }
    // A sign-in whose values were removed is forgotten; a store fault keeps it.
    ledger.retain(|e| {
        !matches!(e.stage, Stage::Waiting | Stage::Enabling)
            || !stored_values(store, &e.bridge, &e.account).is_ok_and(|v| v.is_empty())
    });
    let mut then = Vec::new();
    let mut seen = HashSet::new();
    for e in ledger.entries.clone() {
        if matches!(e.stage, Stage::Tried | Stage::Done) || !seen.insert(e.bridge.clone()) {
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
                ledger.set(&e.bridge, &e.account, Stage::Enabling);
                then.push(Then::Enable(e.bridge));
            }
            Action::Drop => ledger.set(&e.bridge, &e.account, Stage::Tried),
            Action::Fail => {
                ledger.set(&e.bridge, &e.account, Stage::Tried);
                then.push(Then::Fail(e.bridge));
            }
            Action::SignIn => {
                ledger.set(&e.bridge, &e.account, Stage::Tried);
                then.push(match values(store, &e) {
                    Some(v) => Then::Job(e, v),
                    None => Then::Fail(e.bridge),
                });
            }
        }
    }
    warn_unplanned(rt, &ledger, |e| !has(e) && pulled(e));
    if ledger != before && !ledger.save(dir) {
        return;
    }
    let n = rt.notifier();
    for t in then {
        match t {
            Then::Enable(bridge) => {
                tracing::info!(bridge = bridge.as_str(), "synced cloud sign-in: enable");
                n.send(Msg::BridgeEnable(bridge, true));
                n.send(Msg::SyncSoon);
            }
            Then::Fail(bridge) => failed(&n, &bridge),
            Then::Job(e, values) => spawn(rt, &n, e.bridge, values),
        }
    }
}

/// Bridges already warned about this run, so a stuck sign-in is logged once and not every round.
static WARNED: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(Default::default);

/// Warns, once per bridge and run, about a `Done` or `Tried` entry whose account is still
/// `unsigned`: a pulled sign-in sits in the store, but nothing will try it.
fn warn_unplanned(rt: &Runtime, ledger: &Ledger, unsigned: impl Fn(&Entry) -> bool) {
    let ended = |e: &Entry| matches!(e.stage, Stage::Done | Stage::Tried);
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
    Ledger::default().save(rt.data_dir());
}

/// Runs the one sign-in of `bridge` once its provider is ready.
fn spawn(rt: &Runtime, n: &Notifier, bridge: String, values: HashMap<String, SecretString>) {
    let Some(b) = rt.bridges.get(&bridge) else {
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
                    Outcome::Failed
                }
            };
            // The user started a sign-in of their own meanwhile: leave their dialog alone.
            if let Outcome::Verify(LoginStep::UserInput { login_id, .. }) = &outcome
                && lock(&maps.pending).contains_key(&bridge)
            {
                return provider.cancel(login_id).await;
            }
            report(outcome, &maps, &bridge, &n);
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

/// Tells the user how the sign-in ended.
fn report(outcome: Outcome, maps: &LoginMaps, bridge: &str, n: &Notifier) {
    match outcome {
        Outcome::Done => n.banner(BannerKind::Success, i18n::login_done(bridge)),
        Outcome::Verify(step) => {
            on_login_step(maps, bridge, None, Ok(step), n);
            n.send(Msg::OpenBridge(bridge.to_owned()));
            n.banner(BannerKind::Warning, words::replay_verify());
        }
        Outcome::Failed => failed(n, bridge),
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
