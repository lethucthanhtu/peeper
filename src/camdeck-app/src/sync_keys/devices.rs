//! The ids of the devices this PC last saw in the account's device list, kept locally so that a
//! device added while the PC was closed still shows in the "devices changed" row (ADR-0077).
//!
//! Not secret, but kept in the same local store as the other sync entries and bound to the
//! account the same way as the Strict flag: an entry made for another account reads as nothing.

use camdeck_sync::keys::LocalKeyStore;

use crate::sync_flow::Account;
use crate::sync_mode::account_tag;

/// Where the last list is kept.
pub const DEVICES_SEEN_NAME: &str = "sync/devices-seen";

/// More ids than this are not kept. The store holds `MAX_SECRET_BYTES`; this stays far below it.
const MAX_IDS: usize = 30;

/// The ids saved for `account`, or `None` when nothing was saved (the first list ever) or the
/// entry belongs to another account or cannot be read.
pub fn load(store: &dyn LocalKeyStore, account: &Account) -> Option<Vec<String>> {
    let bytes = store.load(DEVICES_SEEN_NAME).ok().flatten()?;
    let rest = bytes.strip_prefix(account_tag(account).as_slice())?;
    let text = std::str::from_utf8(rest).ok()?;
    Some(
        text.lines()
            .filter(|l| !l.is_empty())
            .map(str::to_owned)
            .collect(),
    )
}

/// Save the ids the user has seen. A store that cannot save leaves the old list, which at worst
/// shows a device once more.
pub fn save(store: &dyn LocalKeyStore, account: &Account, ids: &[String]) {
    // A list over the cap cannot be kept whole, and a cut one would report the cut ids as added
    // in every session: keep nothing, so no list is compared.
    if ids.len() > MAX_IDS {
        store.delete(DEVICES_SEEN_NAME);
        return;
    }
    if load(store, account).as_deref() == Some(ids) {
        return; // unchanged: every refresh of the list would otherwise rewrite the store
    }
    let mut bytes = account_tag(account).to_vec();
    for id in ids {
        bytes.extend_from_slice(id.as_bytes());
        bytes.push(b'\n');
    }
    let _ = store.save(DEVICES_SEEN_NAME, &bytes);
}
