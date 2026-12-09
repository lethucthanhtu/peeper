//! Which folders Peeper may write user files to: snapshots, recordings, clips and the photo
//! folder of a Studio import.
//!
//! This is the one place that decides it, so every caller (clip export, import, Settings >
//! Storage) gives the same answer. A folder must be an absolute path. A folder on the Windows
//! system drive (usually C:) is allowed, but [`AcceptedDir::on_system_drive`] is set so the caller
//! can show [`system_drive_warning`] next to it (owner decision D1, UX-06: many laptops have only
//! C:, so the old hard block was a dead end).

use std::path::{Component, Path, PathBuf, Prefix};

use crate::i18n::{self, Key};

/// Why a folder can't be used at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum DirRejected {
    #[error("folder path is not absolute")]
    NotAbsolute,
}

/// A folder Peeper may write to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AcceptedDir {
    /// The folder, with doubled separators collapsed.
    pub path: PathBuf,
    /// The folder is on the Windows system drive. Saving there works; show
    /// [`system_drive_warning`] so the user knows the trade-off.
    pub on_system_drive: bool,
}

/// Checks a folder typed, picked or imported by the user.
pub fn accept_dir(p: &Path) -> Result<AcceptedDir, DirRejected> {
    if !p.is_absolute() {
        return Err(DirRejected::NotAbsolute);
    }
    Ok(AcceptedDir {
        path: camdeck_config::paths::collapse_separators(p),
        on_system_drive: on_system_drive(p),
    })
}

/// The path starts with the Windows system drive: C:, or the drive named by `%SystemDrive%`.
pub fn on_system_drive(p: &Path) -> bool {
    let system = system_drive_letter();
    matches!(
        p.components().next(),
        Some(Component::Prefix(prefix))
            if matches!(prefix.kind(), Prefix::Disk(d) | Prefix::VerbatimDisk(d)
                if is_system_letter(d, system))
    )
}

/// The sentence shown under a folder that is on the system drive.
pub fn system_drive_warning() -> &'static str {
    i18n::t(Key::StorageSystemDriveWarning)
}

fn system_drive_letter() -> Option<u8> {
    std::env::var("SystemDrive")
        .ok()
        .and_then(|v| v.bytes().next())
}

fn is_system_letter(d: u8, system: Option<u8>) -> bool {
    d.eq_ignore_ascii_case(&b'C') || system.is_some_and(|s| d.eq_ignore_ascii_case(&s))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_on_c_is_accepted_and_flagged() {
        let got = accept_dir(Path::new(r"C:\Users\me\Pictures")).unwrap();
        assert!(got.on_system_drive);
        assert_eq!(got.path, PathBuf::from(r"C:\Users\me\Pictures"));
    }

    #[test]
    fn a_lower_case_or_verbatim_c_path_is_flagged_too() {
        assert!(on_system_drive(Path::new(r"c:\Peeper")));
        assert!(on_system_drive(Path::new(r"\\?\C:\Peeper")));
    }

    #[test]
    fn another_drive_is_flagged_only_when_windows_boots_from_it() {
        assert!(!is_system_letter(b'E', None));
        assert!(!is_system_letter(b'E', Some(b'C')));
        assert!(is_system_letter(b'd', Some(b'D')));
    }

    #[test]
    fn a_relative_folder_is_rejected() {
        assert_eq!(
            accept_dir(Path::new(r"photos")),
            Err(DirRejected::NotAbsolute)
        );
    }

    #[test]
    fn doubled_separators_are_collapsed() {
        let got = accept_dir(Path::new(r"E:\\Peeper\\shots")).unwrap();
        assert_eq!(got.path, PathBuf::from(r"E:\Peeper\shots"));
    }

    #[test]
    fn the_warning_has_text_in_every_language() {
        for lang in [i18n::Lang::En, i18n::Lang::Vi] {
            assert!(!i18n::tr(lang, Key::StorageSystemDriveWarning).is_empty());
        }
    }
}
