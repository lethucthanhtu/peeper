//! The `bridge_account` record (ADR-0084): the cloud accounts a person has, so each of their
//! devices lists every account and can ask for a sign-in to it, and the account each cloud camera
//! belongs to.
//!
//! A record holds the bridge, the account id and the full account name as its label; never a
//! credential, token or secret-store ref. A pulled account this device does not have becomes a
//! shell in the config file: listed by name, not signed in. Bridges keep their accounts in the
//! config file, so the caller writes [`apply`] there too. Older builds do not sync this kind and
//! skip its rows unread.

use camdeck_config::model::{AccountMeta, CameraAccount, CameraConfig, Config};
use camdeck_core::ids::DeviceId;
use camdeck_sync::RecordKind;
use camdeck_sync::records::merge::{Change, LocalItem};
use serde::{Deserialize, Serialize};

use super::bridge_login::{label_ok, name_ok};
use super::mapper::{Decoded, SCHEMA, decode as decode_config};

/// Local id prefix of an account record: `bridge-account:<bridge>:<account id>`.
pub const ID_PREFIX: &str = "bridge-account:";

/// A cloud account as it syncs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgeAccountPayload {
    /// The payload schema, [`SCHEMA`].
    pub schema: u32,
    /// The bridge id, such as `ezviz`.
    pub bridge: String,
    /// The account id on that bridge.
    pub account_id: String,
    /// The full account name, shown where the account asks for a sign-in.
    pub label: String,
}

/// The local id of the record of `account_id` on `bridge`.
pub fn local_id(bridge: &str, account_id: &str) -> String {
    format!("{ID_PREFIX}{bridge}:{account_id}")
}

impl BridgeAccountPayload {
    /// The payload of `account` on `bridge`; its label is the display name, or the id without one.
    pub fn of(bridge: &str, account: &AccountMeta) -> BridgeAccountPayload {
        BridgeAccountPayload {
            schema: SCHEMA,
            bridge: bridge.to_owned(),
            account_id: account.account_id.clone(),
            label: label_of(account).to_owned(),
        }
    }

    /// The local id of this record.
    pub fn local_id(&self) -> String {
        local_id(&self.bridge, &self.account_id)
    }

    pub(super) fn usable(&self) -> bool {
        self.schema == SCHEMA
            && name_ok(&self.bridge)
            && name_ok(&self.account_id)
            && !self.label.is_empty()
            && label_ok(&self.label)
    }
}

fn label_of(account: &AccountMeta) -> &str {
    account
        .display_name
        .as_deref()
        .filter(|n| !n.is_empty())
        .unwrap_or(&account.account_id)
}

/// Read an account payload. `None` when it is malformed, of another schema or out of range.
pub fn decode(payload: &[u8]) -> Option<BridgeAccountPayload> {
    serde_json::from_slice::<BridgeAccountPayload>(payload)
        .ok()
        .filter(BridgeAccountPayload::usable)
}

/// One item per account of `cfg`, the config file's account list.
pub fn items(cfg: &Config) -> Vec<LocalItem> {
    cfg.bridges
        .iter()
        .flat_map(|(bridge, b)| {
            b.accounts
                .iter()
                .map(|a| BridgeAccountPayload::of(bridge, a))
        })
        .filter(BridgeAccountPayload::usable)
        .map(|p| LocalItem {
            kind: RecordKind::BridgeAccount,
            local_id: p.local_id(),
            // A struct of strings and a number; serialising cannot fail.
            payload: serde_json::to_vec(&p).unwrap_or_default(),
        })
        .collect()
}

/// The account bridge camera `cam` belongs to: the link kept in `cfg`, else the only account of
/// its bridge, else the one account that holds its device key or has its user name as id.
pub fn account_of(cfg: &Config, cam: &CameraConfig) -> Option<CameraAccount> {
    let (bridge, _) = cam.id.bridge_parts()?;
    if let Some(kept) = cfg.camera_accounts.get(cam.id.as_str()) {
        return link_ok(kept, cam.id.as_str()).then(|| kept.clone());
    }
    let accounts = &cfg.bridges.get(bridge)?.accounts;
    let owner = match accounts.as_slice() {
        [only] => only,
        many => {
            let key = format!("device-key/{}", cam.id.as_str().replace(':', "/"));
            let mut owners = many.iter().filter(|a| {
                a.credential_refs.contains(&key)
                    || cam.username.as_deref() == Some(a.account_id.as_str())
            });
            let owner = owners.next()?;
            if owners.next().is_some() {
                return None;
            }
            owner
        }
    };
    let link = CameraAccount {
        bridge: bridge.to_owned(),
        account_id: owner.account_id.clone(),
    };
    link_ok(&link, cam.id.as_str()).then_some(link)
}

/// Whether `link` can name the account of camera `device_id`: an account of the camera's bridge.
pub(super) fn link_ok(link: &CameraAccount, device_id: &str) -> bool {
    DeviceId::new(device_id)
        .bridge_parts()
        .is_some_and(|(bridge, _)| bridge == link.bridge)
        && name_ok(&link.account_id)
}

/// Keeps the inferred account of each bridge camera of `cfg` that has none kept, so a camera keeps
/// its account when another account of its bridge arrives later. Returns how many were kept.
pub fn keep_links(cfg: &mut Config) -> usize {
    let found: Vec<_> = cfg
        .camera
        .iter()
        .filter(|c| !cfg.camera_accounts.contains_key(c.id.as_str()))
        .filter_map(|c| Some((c.id.as_str().to_owned(), account_of(cfg, c)?)))
        .collect();
    let n = found.len();
    cfg.camera_accounts.extend(found);
    n
}

/// Apply the account part of merged `changes` to `cfg`: a pulled account this device lacks
/// becomes a shell (its name, no credential refs), a known one takes the pulled name and keeps
/// its refs; a pulled delete drops a shell only, as an account signed in here has a sign-in of
/// its own. A pulled camera keeps the account it names. Returns how many entries changed.
pub fn apply(cfg: &mut Config, changes: &[Change]) -> usize {
    let mut done = 0;
    for change in changes {
        let changed = match change {
            Change::Upsert {
                kind: RecordKind::BridgeAccount,
                payload,
                ..
            } => decode(payload).is_some_and(|p| keep_shell(cfg, p)),
            Change::Upsert {
                kind: RecordKind::Camera,
                local_id,
                payload,
            } => match decode_config(RecordKind::Camera, payload) {
                Some(Decoded::Camera(p)) => {
                    p.account.filter(|a| link_ok(a, local_id)).is_some_and(|a| {
                        cfg.camera_accounts.insert(local_id.clone(), a.clone()) != Some(a)
                    })
                }
                _ => false,
            },
            Change::Delete {
                kind: RecordKind::BridgeAccount,
                local_id: id,
            } => drop_shell(cfg, id),
            Change::Delete {
                kind: RecordKind::Camera,
                local_id: id,
            } => cfg.camera_accounts.remove(id).is_some(),
            _ => false,
        };
        done += usize::from(changed);
    }
    done
}

fn keep_shell(cfg: &mut Config, p: BridgeAccountPayload) -> bool {
    let accounts = &mut cfg.bridges.entry(p.bridge).or_default().accounts;
    match accounts.iter_mut().find(|a| a.account_id == p.account_id) {
        Some(a) if label_of(a) == p.label => false,
        Some(a) => {
            a.display_name = Some(p.label);
            true
        }
        None => {
            accounts.push(AccountMeta {
                account_id: p.account_id,
                display_name: Some(p.label),
                credential_refs: Vec::new(),
            });
            true
        }
    }
}

fn drop_shell(cfg: &mut Config, id: &str) -> bool {
    let mut dropped = false;
    for (bridge, b) in &mut cfg.bridges {
        b.accounts.retain(|a| {
            let gone = a.credential_refs.is_empty() && local_id(bridge, &a.account_id) == id;
            dropped |= gone;
            !gone
        });
    }
    dropped
}

#[cfg(test)]
#[path = "bridge_account_tests.rs"]
mod tests;
