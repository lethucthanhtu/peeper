//! Is a folder on the Windows system drive?
//!
//! Owner decision D1 (UX-06): Peeper may save snapshots, recordings, clips and imported photos
//! on the system drive, but it says so next to the folder, because a full system drive slows
//! Windows down. `ui::settings::accept_dir` only refuses a path that is not absolute; this
//! module answers "show the warning?" for every flow that picks a folder (clip export, the
//! Studio import, Settings > Storage) so they all agree.

use std::path::{Component, Path, Prefix};

use crate::i18n::{self, Key};

/// The path is on the drive Windows runs from, as named by `%SystemDrive%`.
pub fn is_on_system_drive(path: &Path) -> bool {
    is_on_drive(path, system_drive_letter())
}

/// The sentence shown under a folder that is on the system drive.
pub fn system_drive_warning() -> &'static str {
    i18n::t(Key::SettingsDirOnSystemDrive)
}

fn system_drive_letter() -> Option<u8> {
    std::env::var("SystemDrive")
        .ok()
        .and_then(|v| v.bytes().next())
        .filter(u8::is_ascii_alphabetic)
}

/// The path is on drive `system` (a letter, any case); `None` or a path with no drive is on none.
pub(crate) fn is_on_drive(path: &Path, system: Option<u8>) -> bool {
    let Some(system) = system else {
        return false;
    };
    matches!(
        path.components().next(),
        Some(Component::Prefix(prefix))
            if matches!(prefix.kind(), Prefix::Disk(d) | Prefix::VerbatimDisk(d)
                if d.eq_ignore_ascii_case(&system))
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_on_the_system_drive_is_flagged_in_any_case_or_form() {
        assert!(is_on_drive(Path::new(r"C:\Users\me\Pictures"), Some(b'C')));
        assert!(is_on_drive(Path::new(r"c:\Peeper"), Some(b'C')));
        assert!(is_on_drive(Path::new(r"\\?\C:\Peeper"), Some(b'c')));
        assert!(is_on_drive(Path::new("C:/Peeper"), Some(b'C')));
    }

    #[test]
    fn another_drive_is_not_flagged() {
        assert!(!is_on_drive(Path::new(r"E:\Peeper"), Some(b'C')));
        assert!(is_on_drive(Path::new(r"D:\Peeper"), Some(b'D')));
    }

    #[test]
    fn nothing_is_flagged_when_the_system_drive_is_unknown_or_the_path_has_no_drive() {
        assert!(!is_on_drive(Path::new(r"C:\Peeper"), None));
        assert!(!is_on_drive(Path::new(r"photos"), Some(b'C')));
        assert!(!is_on_drive(Path::new(r"\\server\share\x"), Some(b'C')));
    }

    #[test]
    fn the_live_check_agrees_with_the_environment() {
        if let Some(d) = system_drive_letter() {
            let root = format!("{}:\\Peeper", d as char);
            assert!(is_on_system_drive(Path::new(&root)));
        }
    }

    #[test]
    fn the_warning_has_text_in_every_language() {
        for lang in [i18n::Lang::En, i18n::Lang::Vi] {
            assert!(!i18n::tr(lang, Key::SettingsDirOnSystemDrive).is_empty());
        }
    }
}
