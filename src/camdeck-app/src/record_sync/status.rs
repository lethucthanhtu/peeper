//! Where each cloud account and each camera stands in the sync (ADR-0084 (b) 3): one status with
//! a specific reason, so the user sees which account needs which step. Pure; no UI, no I/O.

use std::collections::{BTreeMap, BTreeSet};

use camdeck_config::model::{AccountMeta, BridgeConfig, CameraAccount, CameraConfig, Config};
use camdeck_config::store::LoadOutcome;
use camdeck_core::ids::ProviderKind;

use super::bridge_account::account_of;
use super::bridge_login::allowed_fields;
use super::bridge_login_store::UnsyncedSignIn;
use crate::state::AppState;

static NO_BRIDGES: BTreeSet<(String, String)> = BTreeSet::new();

/// What the app knows from the config file besides its own state: bridges save their accounts
/// to the file directly, and the camera-to-account links live only there.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Inventory {
    pub bridges: BTreeMap<String, BridgeConfig>,
    pub camera_accounts: BTreeMap<String, CameraAccount>,
    /// `(bridge, account id)` of synced sign-ins that were tried here and wait for the user's
    /// step (a code).
    pub asking_code: BTreeSet<(String, String)>,
    /// The config file could not be read, so nothing above is known.
    pub unreadable: bool,
}

impl Inventory {
    /// The inventory of a loaded config file. A file that could not be read (as opposed to one
    /// from a newer app, which is read-only but read) leaves everything unknown.
    pub fn of(loaded: &LoadOutcome<Config>, asking_code: BTreeSet<(String, String)>) -> Self {
        Inventory {
            bridges: loaded.value.bridges.clone(),
            camera_accounts: loaded.value.camera_accounts.clone(),
            asking_code,
            unreadable: loaded.read_only && !loaded.warnings.is_empty(),
        }
    }
}

/// Why an account (or a camera through it) needs a sign-in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignInWhy {
    /// The account came from another device and is not signed in on this one.
    NotHere,
    /// Signed in here, but the sign-in is not stored for sync, so other devices cannot use it.
    NotSynced,
}

/// Why a status cannot be worked out, or a camera cannot sync.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unsupported {
    /// The config file could not be read.
    ConfigUnreadable,
    /// The account list was not read yet.
    NotChecked,
    /// The bridge is turned off or not installed here.
    BridgeOff(String),
    /// The bridge keeps no sign-in that can sync.
    NoSyncedSignIn(String),
    /// No synced record says which account the camera belongs to.
    AccountUnknown,
    /// The camera's provider is neither LAN nor a bridge.
    UnknownProvider,
}

/// One status per account or camera.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ItemStatus {
    Synced,
    /// A LAN camera waits for its password on this device.
    NeedsPassword,
    NeedsSignIn {
        bridge: String,
        account_id: String,
        label: String,
        why: SignInWhy,
    },
    /// The vendor asked this device for a code (SMS, CAPTCHA) on this bridge.
    NeedsCode(String),
    /// "Sync camera passwords" is off on this device.
    NotShared,
    Unsupported(Unsupported),
}

/// What the status of every item depends on.
pub struct Facts<'a> {
    /// The app config with the file's accounts and links merged in.
    pub cfg: &'a Config,
    pub sync_passwords: bool,
    pub unsynced: &'a [UnsyncedSignIn],
    /// `(bridge, account id)` of sign-ins that wait for a code.
    pub asking_code: &'a BTreeSet<(String, String)>,
}

impl<'a> Facts<'a> {
    /// The facts of `state`, about `cfg` from [`config_of`].
    pub fn of(state: &'a AppState, cfg: &'a Config) -> Facts<'a> {
        Facts {
            cfg,
            sync_passwords: state.settings.sync_passwords,
            unsynced: &state.unsynced_sign_ins,
            asking_code: (state.sync_inventory.as_ref()).map_or(&NO_BRIDGES, |i| &i.asking_code),
        }
    }
}

/// The config the statuses of `state` are worked out from, or why there is none.
pub fn config_of(state: &AppState) -> Result<Config, Unsupported> {
    match &state.sync_inventory {
        None => Err(Unsupported::NotChecked),
        Some(inv) if inv.unreadable => Err(Unsupported::ConfigUnreadable),
        Some(inv) => Ok(merged(state.to_config(), inv)),
    }
}

/// `state_cfg` with the accounts and links of `inv`, the way a round sees them: the file's
/// accounts replace the state's.
pub fn merged(mut state_cfg: Config, inv: &Inventory) -> Config {
    for (id, b) in &mut state_cfg.bridges {
        b.accounts = (inv.bridges.get(id)).map_or_else(Vec::new, |d| d.accounts.clone());
    }
    for (id, d) in &inv.bridges {
        state_cfg
            .bridges
            .entry(id.clone())
            .or_insert_with(|| d.clone());
    }
    state_cfg.camera_accounts.clone_from(&inv.camera_accounts);
    state_cfg
}

/// The name an account is shown with.
pub fn label(a: &AccountMeta) -> String {
    a.display_name
        .clone()
        .unwrap_or_else(|| a.account_id.clone())
}

/// The status of `account` on `bridge`.
pub fn account_status(f: &Facts<'_>, bridge: &str, account: &AccountMeta) -> ItemStatus {
    if !f.cfg.bridges.get(bridge).is_some_and(|b| b.enabled) {
        return ItemStatus::Unsupported(Unsupported::BridgeOff(bridge.to_owned()));
    }
    let tried = |(b, a): &(String, String)| b == bridge && *a == account.account_id;
    // Only an account still without a sign-in here waits for its code.
    if account.credential_refs.is_empty() && f.asking_code.iter().any(tried) {
        return ItemStatus::NeedsCode(bridge.to_owned());
    }
    let needs = |why| ItemStatus::NeedsSignIn {
        bridge: bridge.to_owned(),
        account_id: account.account_id.clone(),
        label: label(account),
        why,
    };
    // A shell pulled from another device holds no credential of its own yet.
    if account.credential_refs.is_empty() {
        return needs(SignInWhy::NotHere);
    }
    if !f.sync_passwords {
        return ItemStatus::NotShared;
    }
    if allowed_fields(bridge).is_empty() {
        return ItemStatus::Unsupported(Unsupported::NoSyncedSignIn(bridge.to_owned()));
    }
    let unsynced =
        (f.unsynced.iter()).any(|u| u.bridge == bridge && u.account_id == account.account_id);
    if unsynced {
        return needs(SignInWhy::NotSynced);
    }
    ItemStatus::Synced
}

/// The status of camera `cam`: a LAN camera by its password, a cloud camera by its account.
pub fn camera_status(f: &Facts<'_>, cam: &CameraConfig) -> ItemStatus {
    match cam.provider.kind() {
        Some(ProviderKind::Lan) if cam.needs_secret => ItemStatus::NeedsPassword,
        Some(ProviderKind::Lan) if !f.sync_passwords => ItemStatus::NotShared,
        Some(ProviderKind::Lan) => ItemStatus::Synced,
        Some(ProviderKind::Bridge(id)) => {
            let bridge = id.as_str();
            if !f.cfg.bridges.get(bridge).is_some_and(|b| b.enabled) {
                return ItemStatus::Unsupported(Unsupported::BridgeOff(bridge.to_owned()));
            }
            let account = account_of(f.cfg, cam).and_then(|link| {
                (f.cfg.bridges.get(&link.bridge)?.accounts.iter())
                    .find(|a| a.account_id == link.account_id)
            });
            match account {
                Some(a) => account_status(f, bridge, a),
                None => ItemStatus::Unsupported(Unsupported::AccountUnknown),
            }
        }
        None => ItemStatus::Unsupported(Unsupported::UnknownProvider),
    }
}

/// Whether `s` means some cloud account cannot sync from or to this device yet.
pub fn unsynced_account(s: &ItemStatus) -> bool {
    matches!(s, ItemStatus::NeedsSignIn { .. } | ItemStatus::NeedsCode(_))
}

/// The bridges with an account that cannot sync yet, the ones whose rows say so: it needs a
/// sign-in or a code.
pub fn unsynced_bridges(f: &Facts<'_>) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for (bridge, b) in &f.cfg.bridges {
        if (b.accounts.iter()).any(|a| unsynced_account(&account_status(f, bridge, a))) {
            out.insert(bridge.clone());
        }
    }
    out
}

/// [`unsynced_bridges`] of `state`; none while the file is not known, since no row says so.
pub fn unsynced_of(state: &AppState) -> BTreeSet<String> {
    match config_of(state) {
        Ok(cfg) => unsynced_bridges(&Facts::of(state, &cfg)),
        Err(_) => BTreeSet::new(),
    }
}

#[cfg(test)]
#[path = "status_tests.rs"]
mod tests;
