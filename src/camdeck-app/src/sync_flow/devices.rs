//! What changed in the device list, for the "devices changed" row (ADR-0051, ADR-0077).

use super::KeyView;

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
    pub fn added_since(ids: &[String], after: &KeyView) -> Option<DeviceNotice> {
        let added: Vec<String> = after
            .devices
            .iter()
            .filter(|d| !d.this_device && !ids.contains(&d.id))
            .map(|d| d.name.clone())
            .collect();
        (!added.is_empty()).then_some(DeviceNotice {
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
