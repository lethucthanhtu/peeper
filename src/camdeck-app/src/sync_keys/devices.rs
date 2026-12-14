//! The ids of the devices this PC last saw in the account's device list, kept locally so that a
//! device added while the PC was closed still shows in the "devices changed" row (ADR-0077).
//!
//! Not secret, but kept in the same local store as the other sync entries and bound to the
//! account the same way as the Strict flag: an entry made for another account reads as nothing.

use camdeck_sync::keys::LocalKeyStore;

use crate::sync_flow::{Account, cut_marker};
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
///
/// The ids are joined by newlines, so an id that is not plain letters, digits and dashes is
/// skipped: it could split into two ids or pass for the cut marker. Over the cap, the first
/// [`MAX_IDS`] ids are kept with a marker that counts the rest, so the baseline is never lost.
pub fn save(store: &dyn LocalKeyStore, account: &Account, ids: &[String]) {
    let mut kept: Vec<String> = ids.iter().filter(|id| is_plain(id)).cloned().collect();
    if kept.len() > MAX_IDS {
        let cut = kept.len() - MAX_IDS;
        kept.truncate(MAX_IDS);
        kept.push(cut_marker(cut));
    }
    if load(store, account).as_deref() == Some(kept.as_slice()) {
        return; // unchanged: every refresh of the list would otherwise rewrite the store
    }
    let mut bytes = account_tag(account).to_vec();
    for id in &kept {
        bytes.extend_from_slice(id.as_bytes());
        bytes.push(b'\n');
    }
    let _ = store.save(DEVICES_SEEN_NAME, &bytes);
}

/// A device id that can be stored in the list as is.
fn is_plain(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}
