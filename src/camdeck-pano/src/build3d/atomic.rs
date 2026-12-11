//! Whole-file writes for the build's work folder.

use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

/// How many random temporary names to try before giving up.
const TEMP_TRIES: u32 = 8;

/// Writes `bytes` to `target` through a new temporary file next to it, a flush to disk and a
/// rename, so a reader (or the next build) never sees half a file. The temporary file has a
/// random name and is created only if no file of that name exists, as in
/// `camdeck_config::atomic::write_atomic`, so two writers never share one; it is removed if
/// the write fails. (camdeck-config is not a dependency of this crate: the app links pano with
/// light default features, see `scripts/check-deps.ps1`.)
pub(super) fn write_atomic(target: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let (temp, mut file) = create_temp(target)?;
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    let outcome = written.and_then(|()| std::fs::rename(&temp, target));
    if outcome.is_err() {
        // Best effort: the write already failed, and that is the error to report.
        let _ = std::fs::remove_file(&temp);
    }
    outcome
}

/// Creates `<target>.<16 hex digits>.tmp`, a name no other file has.
fn create_temp(target: &Path) -> std::io::Result<(PathBuf, File)> {
    for _ in 0..TEMP_TRIES {
        let mut name = target.as_os_str().to_owned();
        name.push(format!(".{:016x}.tmp", fastrand::u64(..)));
        let temp = PathBuf::from(name);
        match OpenOptions::new().write(true).create_new(true).open(&temp) {
            Ok(file) => return Ok((temp, file)),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::new(
        ErrorKind::AlreadyExists,
        "no free temporary file name",
    ))
}

#[cfg(test)]
mod tests;
