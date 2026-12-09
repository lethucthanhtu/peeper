//! Whether a folder sits on the Windows system drive, shared by Settings and the clip export.
//!
//! Small stand-in with the signature of `crate::storage_drive::is_on_system_drive`; callers switch
//! to that one when it lands.

use std::path::{Component, Path, Prefix};

/// Whether `path` is on the disk `drive` (a drive letter, any case). Network paths are on no disk.
pub fn is_on_drive(path: &Path, drive: u8) -> bool {
    matches!(
        path.components().next(),
        Some(Component::Prefix(prefix))
            if matches!(prefix.kind(), Prefix::Disk(d) | Prefix::VerbatimDisk(d) if d.eq_ignore_ascii_case(&drive))
    )
}

/// Whether `path` sits on the Windows system drive: C: or the drive named by `%SystemDrive%`.
pub fn is_on_system_drive(path: &Path) -> bool {
    let env_letter = std::env::var("SystemDrive")
        .ok()
        .and_then(|v| v.bytes().next());
    is_on_drive(path, b'C') || env_letter.is_some_and(|e| is_on_drive(path, e))
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_on_its_own_drive_in_any_spelling() {
        for p in [r"C:\Users\x", r"c:\x", r"\\?\C:\x", "C:/x"] {
            assert!(is_on_drive(Path::new(p), b'C'), "{p}");
            assert!(is_on_drive(Path::new(p), b'c'), "{p}");
            assert!(!is_on_drive(Path::new(p), b'E'), "{p}");
        }
    }

    #[test]
    fn network_and_relative_paths_are_on_no_drive() {
        for p in [r"\\server\share\x", "clips", r"\x"] {
            assert!(!is_on_drive(Path::new(p), b'C'), "{p}");
        }
    }
}
