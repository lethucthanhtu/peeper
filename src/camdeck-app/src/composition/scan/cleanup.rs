//! Removes the scan folders that the 2D map made and no longer needs (ADR-0046, ADR-0078
//! section 4).
//!
//! The map scans by itself, so its folders would pile up. Once a map scan of a camera has
//! completed, the map's older folders of that camera go. Everything else stays: scans the user
//! started, folders that do not say who started them, and anything that is not exactly what a
//! scan writes.

use std::io;
use std::path::Path;

use camdeck_pano::manifest::{MANIFEST_FILE, Outcome, ScanManifest, StartOrigin};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

/// Removes from `root` the folders of earlier map scans of the camera in `newest`, the final
/// manifest of the scan that just ended. Does nothing unless that was a completed map scan.
///
/// A scan that is still running started after `newest`, so its folder is not one of them unless
/// the clock was set back in between: its manifest looks like that of a scan a crash cut off.
pub(super) fn remove_older(root: &Path, newest: &ScanManifest) {
    if newest.outcome != Outcome::Done || newest.origin != Some(StartOrigin::Map) {
        return;
    }
    let entries = match std::fs::read_dir(root) {
        Ok(entries) => entries,
        Err(e) => return warn("scan folders not listed", &e),
    };
    for entry in entries.flatten() {
        let dir = entry.path();
        if !is_replaced(&dir, newest) {
            continue;
        }
        if let Err(e) = std::fs::remove_dir_all(&dir) {
            warn("old scan folder not removed", &e);
        }
    }
}

/// Whether `dir` is the folder of an earlier map scan of the same camera. Any doubt is a no.
fn is_replaced(dir: &Path, newest: &ScanManifest) -> bool {
    let Some(old) = manifest_of(dir) else {
        return false;
    };
    old.origin == Some(StartOrigin::Map)
        && old.device_id == newest.device_id
        && old.id != newest.id
        && dir.file_name().is_some_and(|name| name == old.id.as_str())
        && is_older(&old, newest)
}

/// The manifest in `dir`, when both are the real thing and not a link to somewhere else.
fn manifest_of(dir: &Path) -> Option<ScanManifest> {
    let file = dir.join(MANIFEST_FILE);
    // `symlink_metadata` does not follow links; a Windows junction is a link here too.
    let real_dir = std::fs::symlink_metadata(dir).ok()?.is_dir();
    let real_file = std::fs::symlink_metadata(&file).ok()?.is_file();
    if !(real_dir && real_file) {
        return None;
    }
    ScanManifest::from_json(&std::fs::read_to_string(&file).ok()?).ok()
}

/// Whether `old` started before `newest`; a time that cannot be read is no.
fn is_older(old: &ScanManifest, newest: &ScanManifest) -> bool {
    let started = |m: &ScanManifest| OffsetDateTime::parse(&m.created, &Rfc3339).ok();
    matches!((started(old), started(newest)), (Some(a), Some(b)) if a < b)
}

/// Only the kind: the error text can hold the data folder's path.
fn warn(what: &'static str, e: &io::Error) {
    tracing::warn!(kind = %e.kind(), "{what}");
}

#[cfg(test)]
#[path = "cleanup_tests.rs"]
mod tests;
