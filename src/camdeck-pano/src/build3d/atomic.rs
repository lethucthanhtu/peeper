//! Whole-file writes for the build's work folder.

use std::io::Write;
use std::path::Path;

/// Writes `bytes` to `target` through a temporary file next to it, a flush to disk and a
/// rename, so a reader (or the next build) never sees half a file.
pub(super) fn write_atomic(target: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut temp_name = target.as_os_str().to_owned();
    temp_name.push(".tmp");
    let temp = Path::new(&temp_name);
    let mut file = std::fs::File::create(temp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(temp, target)
}
