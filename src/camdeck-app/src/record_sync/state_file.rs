//! The per-account record sync state on disk (`record-sync.json` in the data folder).
//!
//! The file holds record ids, stamps and digests, never payloads. It names the account it belongs
//! to; a file of another account is not used, so a new sign-in starts fresh and never infers
//! deletes from someone else's mapping. A damaged file is set aside, never silently replaced.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use camdeck_config::atomic::write_atomic;
use camdeck_sync::records::SyncState;
use serde::{Deserialize, Serialize};

use super::applying::ApplyMarker;

/// File name in the data folder.
pub const STATE_FILE: &str = "record-sync.json";

#[derive(Serialize, Deserialize)]
struct OnDisk {
    user_id: String,
    state: SyncState,
    /// A round that applied pulled changes and did not finish (see [`ApplyMarker`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    applying: Option<ApplyMarker>,
}

/// What a round starts from.
#[derive(Debug)]
pub struct Loaded {
    /// The saved state.
    pub state: SyncState,
    /// The marker of a round that stopped between applying and saving, if one did.
    pub applying: Option<ApplyMarker>,
}

/// Where the sync state of one data folder lives. Clones share one lock, so every read, write
/// and delete of the file is serialized: a delete never interleaves with a half-done save.
#[derive(Clone, Debug)]
pub struct StateFile {
    path: PathBuf,
    ops: Arc<Mutex<()>>,
}

impl StateFile {
    /// The state file in the data folder `home`.
    pub fn in_home(home: &Path) -> StateFile {
        StateFile {
            path: home.join(STATE_FILE),
            ops: Arc::new(Mutex::new(())),
        }
    }

    fn guard(&self) -> MutexGuard<'_, ()> {
        self.ops.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The saved state of `user_id`: `Ok(None)` when there is none for that account (no file, or
    /// the file of another account), so the next round starts fresh.
    ///
    /// Anything else is an error and the caller must not carry on with a blank state, which
    /// would drop queued edits and tombstones and then overwrite the file. A damaged file is
    /// moved aside to `record-sync.json.corrupt-<ms>` (kept for inspection) and reported as
    /// [`io::ErrorKind::InvalidData`]; the next load then finds no file. A read that fails for
    /// any other reason (locked, no permission) leaves the file alone and reports that error.
    pub fn load(&self, user_id: &str) -> io::Result<Option<SyncState>> {
        Ok(self.load_round(user_id)?.map(|l| l.state))
    }

    /// As [`StateFile::load`], with the marker of a round that stopped before it saved.
    pub fn load_round(&self, user_id: &str) -> io::Result<Option<Loaded>> {
        let _op = self.guard();
        let bytes = match std::fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        match serde_json::from_slice::<OnDisk>(&bytes) {
            Ok(disk) => Ok((disk.user_id == user_id).then_some(Loaded {
                state: disk.state,
                applying: disk.applying,
            })),
            Err(e) => {
                self.set_aside()?;
                Err(io::Error::new(io::ErrorKind::InvalidData, e))
            }
        }
    }

    /// Moves the damaged file to a `.corrupt-<ms>` name next to it.
    fn set_aside(&self) -> io::Result<()> {
        let ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        let mut name = self.path.clone().into_os_string();
        name.push(format!(".corrupt-{ms}"));
        std::fs::rename(&self.path, PathBuf::from(name))
    }

    /// Save `state` for `user_id`, replacing the file in one step.
    pub fn save(&self, user_id: &str, state: &SyncState) -> io::Result<()> {
        self.save_if(user_id, state, || true).map(drop)
    }

    /// As [`StateFile::save`], but only when `live` still holds once the file is locked.
    /// `Ok(false)` means nothing was written. A cancel or forget that bumps what `live` reads
    /// before it deletes the file therefore cannot be followed by a stale save: the save either
    /// finished first (and the delete removes it) or sees the change and writes nothing.
    pub fn save_if(
        &self,
        user_id: &str,
        state: &SyncState,
        live: impl FnOnce() -> bool,
    ) -> io::Result<bool> {
        self.write_if(user_id, state, None, live)
    }

    /// As [`StateFile::save_if`], keeping `state` as the saved state and adding `marker` for a
    /// round about to hand pulled changes to the app. A later plain save drops the marker.
    pub fn save_applying_if(
        &self,
        user_id: &str,
        state: &SyncState,
        marker: &ApplyMarker,
        live: impl FnOnce() -> bool,
    ) -> io::Result<bool> {
        self.write_if(user_id, state, Some(marker), live)
    }

    fn write_if(
        &self,
        user_id: &str,
        state: &SyncState,
        marker: Option<&ApplyMarker>,
        live: impl FnOnce() -> bool,
    ) -> io::Result<bool> {
        let disk = OnDisk {
            user_id: user_id.to_owned(),
            state: state.clone(),
            applying: marker.cloned(),
        };
        let bytes = serde_json::to_vec(&disk).map_err(io::Error::other)?;
        let _op = self.guard();
        if !live() {
            return Ok(false);
        }
        write_atomic(&self.path, &bytes)?;
        Ok(true)
    }

    /// Remove the file ("Remove sync data from this PC", sign-out with forget).
    pub fn delete(&self) -> io::Result<()> {
        let _op = self.guard();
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
        assert_eq!(file.load(ME).expect("load"), None, "no file is fresh");
        let mut s = SyncState::new("00000000-0000-4000-8000-000000000001".to_owned());
        s.last_full_ms = Some(7);
        file.save(ME, &s).expect("save");
        assert_eq!(file.load(ME).expect("load"), Some(s));
        assert_eq!(
            file.load(OTHER).expect("load"),
            None,
            "another account starts fresh"
        );
        file.delete().expect("delete");
        file.delete().expect("deleting twice is fine");
        assert_eq!(file.load(ME).expect("load"), None);
    }

    #[test]
    fn a_save_that_is_no_longer_live_writes_nothing() {
        let dir = tempfile::tempdir().expect("dir");
        let file = StateFile::in_home(dir.path());
        let s = SyncState::new("00000000-0000-4000-8000-000000000001".to_owned());
        assert!(!file.save_if(ME, &s, || false).expect("save"));
        assert!(!dir.path().join(STATE_FILE).exists());
        assert!(file.save_if(ME, &s, || true).expect("save"));
        assert_eq!(file.load(ME).expect("load"), Some(s));
    }

    fn aside(dir: &Path) -> Vec<PathBuf> {
        std::fs::read_dir(dir)
            .expect("dir")
            .map(|e| e.expect("entry").path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("record-sync.json.corrupt-"))
            })
            .collect()
    }

    #[test]
    fn a_damaged_file_is_set_aside_and_reported() {
        let dir = tempfile::tempdir().expect("dir");
        std::fs::write(dir.path().join(STATE_FILE), b"{oops").expect("write");
        let file = StateFile::in_home(dir.path());
        let err = file
            .load(ME)
            .expect_err("a damaged file is not a fresh start");
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        let kept = aside(dir.path());
        assert_eq!(kept.len(), 1, "the damaged file is kept for inspection");
        assert_eq!(std::fs::read(&kept[0]).expect("read"), b"{oops");
        assert!(!dir.path().join(STATE_FILE).exists());
        assert_eq!(file.load(ME).expect("load"), None, "the next load is fresh");
    }

    #[test]
    fn a_read_error_is_not_a_missing_file() {
        let dir = tempfile::tempdir().expect("dir");
        // A directory where the file belongs cannot be read, and is not "not found".
        std::fs::create_dir(dir.path().join(STATE_FILE)).expect("dir");
        let file = StateFile::in_home(dir.path());
        let err = file.load(ME).expect_err("an unreadable file is an error");
        assert_ne!(err.kind(), io::ErrorKind::NotFound);
        assert_ne!(err.kind(), io::ErrorKind::InvalidData);
        assert!(dir.path().join(STATE_FILE).is_dir(), "left alone");
        assert!(aside(dir.path()).is_empty(), "nothing set aside");
    }
}
