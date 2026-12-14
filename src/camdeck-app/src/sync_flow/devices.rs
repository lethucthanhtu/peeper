//! What changed in the device list, for the "devices changed" row (ADR-0051, ADR-0077).

use super::{Account, KeyView, SyncFlow};

/// The device list changed since the last time this PC fetched it: a device was removed (and the
/// key rotated) or added. Shown until the user has seen it, so a change nobody here made stands
/// out (ADR-0051, residual fork risk).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeviceNotice {
    pub removed: Vec<String>,
    pub added: Vec<String>,
}

impl DeviceNotice {
    /// The devices in `after` that are not among `ids` (the ones this PC saw last time, maybe in
    /// an earlier session), other than this PC itself. Only the added ones can be named: what
    /// was removed in between is gone from the list.
    ///
    /// A cut list ends with a [`cut_marker`]: up to that many unknown devices may be the cut ones,
    /// so the notice shows only when more are unknown, and then names every unknown device.
    /// A cut device that left the account, or this PC among the cut ones, takes one of those
    /// places, so a list over the cap can then hide one new device.
    pub fn added_since(ids: &[String], after: &KeyView) -> Option<DeviceNotice> {
        let added: Vec<String> = after
            .devices
            .iter()
            .filter(|d| !d.this_device && !ids.contains(&d.id))
            .map(|d| d.name.clone())
            .collect();
        (added.len() > cut_count(ids)).then_some(DeviceNotice {
            removed: Vec::new(),
            added,
        })
    }

    /// What changed from `before` to `after`, by device id; `None` when nothing did.
    pub fn between(before: &KeyView, after: &KeyView) -> Option<DeviceNotice> {
        let has = |v: &KeyView, id: &str| v.devices.iter().any(|d| d.id == id);
        let removed: Vec<String> = before
            .devices
            .iter()
            .filter(|d| !has(after, &d.id))
            .map(|d| d.name.clone())
            .collect();
        let added: Vec<String> = after
            .devices
            .iter()
            .filter(|d| !has(before, &d.id))
            .map(|d| d.name.clone())
            .collect();
        (!removed.is_empty() || !added.is_empty()).then_some(DeviceNotice { removed, added })
    }

    pub(super) fn merge(self, newer: DeviceNotice) -> DeviceNotice {
        let mut out = self;
        for name in newer.removed {
            if let Some(i) = out.added.iter().position(|n| *n == name) {
                out.added.remove(i);
            } else {
                out.removed.push(name);
            }
        }
        out.added.extend(newer.added);
        out
    }
}

/// Starts the last line of a saved device list that was cut; device ids never hold it.
const CUT_PREFIX: char = '+';

/// The line that ends a saved device list with `cut` more ids than it holds.
pub fn cut_marker(cut: usize) -> String {
    format!("{CUT_PREFIX}{cut}")
}

/// How many ids the saved list `ids` left out, from its [`cut_marker`]; 0 for a whole list.
fn cut_count(ids: &[String]) -> usize {
    ids.last()
        .and_then(|l| l.strip_prefix(CUT_PREFIX))
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

impl SyncFlow {
    /// What the last session saw of the device list, for `account`. Only the first list after
    /// sign-in uses it: an answer for another account (a quick sign-out and sign-in) or a later
    /// one from an overlapping fetch is dropped, so the first baseline stays.
    pub fn devices_seen_before(&mut self, account: &Account, ids: Vec<String>) {
        if self.account.as_ref() == Some(account)
            && self.key_view.is_none()
            && self.devices_before.is_none()
        {
            self.devices_before = Some(ids);
        }
    }

    /// The list to save as "seen": the one on screen, once no notice is waiting for the user.
    /// While a notice is pending the saved list stays as it was, so a restart before the user
    /// has seen it shows the same notice.
    pub fn devices_to_save(&self) -> Option<(Account, Vec<String>)> {
        let account = self.account.clone()?;
        let view = self
            .key_view
            .as_ref()
            .filter(|_| self.device_notice.is_none())?;
        Some((account, view.devices.iter().map(|d| d.id.clone()).collect()))
    }
}

#[cfg(test)]
mod tests;
