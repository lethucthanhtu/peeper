//! A marker file that survives a native crash while the GPU model loads (ADR-0030).
//!
//! A driver that crashes the process during the Windows ML load or the self-check cannot be
//! caught. The marker is written before that work and deleted after it, pass or fail, so a
//! marker found at start means the previous run died there. Auto then stays on the CPU instead of
//! crashing on every start.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

/// How many guards are alive per marker. Two workers can load at once when the device setting
/// changes during a load, and the marker has to stay until the last one is done.
static ARMED: Mutex<Option<HashMap<PathBuf, usize>>> = Mutex::new(None);

/// Whether the previous run left a marker: it died while loading the GPU model.
pub fn tripped(marker: &Path) -> bool {
    marker.exists()
}

/// Removes the marker, for when the user changes the device setting and so asks for a new try.
pub fn clear(marker: &Path) {
    if let Err(e) = std::fs::remove_file(marker)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        tracing::debug!(kind = ?e.kind(), "could not remove the GPU crash marker");
    }
}

/// The marker exists while this is alive. Dropping it removes the marker unless another guard
/// for the same file is still alive.
#[derive(Debug)]
pub struct Guard {
    marker: PathBuf,
}

impl Guard {
    /// Writes the marker. A marker that cannot be written (read-only folder) is not an error: the
    /// load goes on without the protection.
    pub fn arm(marker: &Path) -> Guard {
        let mut armed = ARMED.lock().unwrap_or_else(PoisonError::into_inner);
        *armed
            .get_or_insert_with(HashMap::new)
            .entry(marker.to_path_buf())
            .or_insert(0) += 1;
        if let Err(e) = std::fs::write(marker, b"loading the GPU model\n") {
            tracing::debug!(kind = ?e.kind(), "could not write the GPU crash marker");
        }
        Guard {
            marker: marker.to_path_buf(),
        }
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        let mut armed = ARMED.lock().unwrap_or_else(PoisonError::into_inner);
        let counts = armed.get_or_insert_with(HashMap::new);
        let last = match counts.get_mut(&self.marker) {
            Some(n) if *n > 1 => {
                *n -= 1;
                false
            }
            _ => {
                counts.remove(&self.marker);
                true
            }
        };
        if last {
            clear(&self.marker);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marker() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("detect-gpu-loading.marker");
        (dir, path)
    }

    #[test]
    fn no_marker_means_the_last_run_did_not_die_loading() {
        let (_dir, m) = marker();
        assert!(!tripped(&m));
    }

    #[test]
    fn the_marker_exists_exactly_while_the_guard_is_alive() {
        let (_dir, m) = marker();
        let g = Guard::arm(&m);
        assert!(tripped(&m));
        drop(g);
        assert!(!tripped(&m));
    }

    #[test]
    fn a_marker_left_by_a_crash_is_seen_and_can_be_cleared() {
        let (_dir, m) = marker();
        // A crash never runs the drop: simulate it with a file written by "the last run".
        std::fs::write(&m, b"x").unwrap();
        assert!(tripped(&m));
        clear(&m);
        assert!(!tripped(&m));
        clear(&m);
    }

    #[test]
    fn the_marker_stays_until_the_last_of_two_overlapping_loads_ends() {
        let (_dir, m) = marker();
        let first = Guard::arm(&m);
        let second = Guard::arm(&m);
        drop(first);
        assert!(tripped(&m), "the second load is still running");
        drop(second);
        assert!(!tripped(&m));
    }

    #[test]
    fn an_unwritable_marker_does_not_stop_the_load() {
        let dir = tempfile::tempdir().unwrap();
        // The parent folder does not exist, so the write fails.
        let m = dir.path().join("missing").join("marker");
        let g = Guard::arm(&m);
        assert!(!tripped(&m));
        drop(g);
    }

    #[test]
    fn the_marker_is_removed_when_the_load_panics() {
        let (_dir, m) = marker();
        let m2 = m.clone();
        let r = std::panic::catch_unwind(move || {
            let _g = Guard::arm(&m2);
            panic!("driver exploded");
        });
        assert!(r.is_err());
        assert!(!tripped(&m));
    }
}
