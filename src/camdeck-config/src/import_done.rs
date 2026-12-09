//! Record of completed EZVIZ Studio imports.
//!
//! `<DataDir>\import-done.toml`; its presence means the one-time import is not offered again.

use std::io;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::atomic::write_atomic;
use crate::paths::DataDir;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportDone {
    pub version: u32,
    /// RFC 3339.
    pub imported_at: String,
    pub source_root: PathBuf,
    pub serials: Vec<String>,
    /// The user chose Skip: nothing was imported, but the offer must not come back.
    /// Missing in files written before this field existed, which were all real imports.
    #[serde(default)]
    pub skipped: bool,
}

/// `None` when the file is missing or corrupt.
pub fn read_import_done(dir: &DataDir) -> Option<ImportDone> {
    let text = std::fs::read_to_string(dir.import_done()).ok()?;
    toml::from_str(&text).ok()
}

pub fn write_import_done(dir: &DataDir, v: &ImportDone) -> io::Result<()> {
    let text = toml::to_string(v).map_err(io::Error::other)?;
    std::fs::create_dir_all(dir.root())?;
    write_atomic(&dir.import_done(), text.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    #[test]
    fn import_done_roundtrip_and_corrupt_is_none() {
        let t = tempfile::tempdir().unwrap();
        let d = DataDir::resolve(Some(t.path().into()), Path::new("E:\\unused"));
        assert!(read_import_done(&d).is_none());
        let v = ImportDone {
            version: 1,
            imported_at: "2026-11-22T10:00:00Z".into(),
            source_root: PathBuf::from(r"E:\Applications\Ezviz Studio"),
            serials: vec!["FAKESN0001".into(), "FAKESN0002".into()],
            skipped: false,
        };
        write_import_done(&d, &v).unwrap();
        assert_eq!(read_import_done(&d), Some(v));
        std::fs::write(d.import_done(), "garbage = [").unwrap();
        assert!(read_import_done(&d).is_none());
    }

    #[test]
    fn file_without_skipped_field_reads_as_a_real_import() {
        let t = tempfile::tempdir().unwrap();
        let d = DataDir::resolve(Some(t.path().into()), Path::new("E:\\unused"));
        std::fs::write(
            d.import_done(),
            "version = 1\nimported_at = \"2026-11-22T10:00:00Z\"\nsource_root = \"E:/Studio\"\nserials = [\"FAKESN0001\"]\n",
        )
        .unwrap();
        let v = read_import_done(&d).expect("old file still parses");
        assert!(!v.skipped);
        assert_eq!(v.serials, vec!["FAKESN0001".to_owned()]);
    }

    #[test]
    fn skipped_flag_roundtrips() {
        let t = tempfile::tempdir().unwrap();
        let d = DataDir::resolve(Some(t.path().into()), Path::new("E:\\unused"));
        let v = ImportDone {
            version: 1,
            imported_at: "2026-12-09T10:00:00Z".into(),
            source_root: PathBuf::new(),
            serials: Vec::new(),
            skipped: true,
        };
        write_import_done(&d, &v).unwrap();
        assert_eq!(read_import_done(&d), Some(v));
    }
}
