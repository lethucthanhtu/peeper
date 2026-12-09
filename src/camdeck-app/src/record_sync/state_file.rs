//! The per-account record sync state on disk (`record-sync.json` in the data folder).
//!
//! The file holds record ids, stamps and digests, never payloads. It names the account it belongs
//! to; a file of another account (or a damaged one) is not used, so a new sign-in starts fresh
//! and never infers deletes from someone else's mapping.

use std::io;
use std::path::{Path, PathBuf};

use camdeck_config::atomic::write_atomic;
use camdeck_sync::records::SyncState;
use serde::{Deserialize, Serialize};

/// File name in the data folder.
pub const STATE_FILE: &str = "record-sync.json";

#[derive(Serialize, Deserialize)]
struct OnDisk {
    user_id: String,
    state: SyncState,
}

/// Where the sync state of one data folder lives.
#[derive(Clone, Debug)]
pub struct StateFile {
    path: PathBuf,
}

impl StateFile {
    /// The state file in the data folder `home`.
    pub fn in_home(home: &Path) -> StateFile {
        StateFile {
            path: home.join(STATE_FILE),
        }
    }

    /// The saved state of `user_id`, or `None` when there is none for that account. A damaged
    /// file is treated as missing: the next round then starts over without inferring deletes.
    pub fn load(&self, user_id: &str) -> Option<SyncState> {
        let bytes = std::fs::read(&self.path).ok()?;
        let disk: OnDisk = serde_json::from_slice(&bytes).ok()?;
        (disk.user_id == user_id).then_some(disk.state)
    }

    /// Save `state` for `user_id`, replacing the file in one step.
    pub fn save(&self, user_id: &str, state: &SyncState) -> io::Result<()> {
        let disk = OnDisk {
            user_id: user_id.to_owned(),
            state: state.clone(),
        };
        let bytes = serde_json::to_vec(&disk).map_err(io::Error::other)?;
        write_atomic(&self.path, &bytes)
    }

    /// Remove the file ("Remove sync data from this PC", sign-out with forget).
    pub fn delete(&self) -> io::Result<()> {
        match std::fs::remove_file(&self.path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: &str = "00000000-0000-4000-8000-0000000000aa";
    const OTHER: &str = "00000000-0000-4000-8000-0000000000bb";

    #[test]
    fn state_is_kept_per_account_and_can_be_removed() {
        let dir = tempfile::tempdir().expect("dir");
        let file = StateFile::in_home(dir.path());
        assert!(file.load(ME).is_none());
        let mut s = SyncState::new("00000000-0000-4000-8000-000000000001".to_owned());
        s.last_full_ms = Some(7);
        file.save(ME, &s).expect("save");
        assert_eq!(file.load(ME), Some(s));
        assert!(file.load(OTHER).is_none(), "another account starts fresh");
        file.delete().expect("delete");
        file.delete().expect("deleting twice is fine");
        assert!(file.load(ME).is_none());
    }

    #[test]
    fn a_damaged_file_counts_as_missing() {
        let dir = tempfile::tempdir().expect("dir");
        std::fs::write(dir.path().join(STATE_FILE), b"{oops").expect("write");
        assert!(StateFile::in_home(dir.path()).load(ME).is_none());
    }
}
