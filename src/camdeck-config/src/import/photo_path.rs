//! Owner: T4. EZVIZ Studio snapshot folder setting.
//!
//! Reads `[Path] PhotoPath` from `config/AppConfig.ini`. Nothing else in that file is read
//! (it also holds `[UserData] UserId`). The caller decides whether the path is usable as a
//! CamDeck snapshot dir (CamDeck never writes to C:).

use std::path::PathBuf;

use super::ini::Ini;

pub fn parse_photo_path(ini: &[u8]) -> Option<PathBuf> {
    let ini = Ini::from_bytes(ini).ok()?;
    ini.get("Path", "PhotoPath")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    const APP_CONFIG: &[u8] = include_bytes!("../../../../tests/fixtures/studio/AppConfig.ini");

    #[test]
    fn photo_path_utf16_bom() {
        assert_eq!(
            &APP_CONFIG[..2],
            b"\xFF\xFE",
            "fixture must be UTF-16LE with a BOM"
        );
        assert_eq!(
            parse_photo_path(APP_CONFIG),
            Some(PathBuf::from(r"E:\Photos\Studio"))
        );
    }

    #[test]
    fn missing_or_empty_photo_path_is_none() {
        assert_eq!(parse_photo_path(b"[Path]\r\nRecordPath=E:\\V\r\n"), None);
        assert_eq!(parse_photo_path(b"[Path]\r\nPhotoPath=\r\n"), None);
        assert_eq!(parse_photo_path(b"[Other]\r\nPhotoPath=E:\\X\r\n"), None);
        assert_eq!(parse_photo_path(b"\xFF\xFEa"), None);
    }
}
