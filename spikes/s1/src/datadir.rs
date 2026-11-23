//! `<DataDir>` / `<S1Dir>` resolution. Nothing the spike writes goes on C:, and there is no
//! fallback to %TEMP%, %APPDATA% or %LOCALAPPDATA%.
use anyhow::Result;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

pub const DEFAULT_DATA_DIR: &str = r"E:\Applications\CamDeck\data";

/// `CAMDECK_HOME` if set and non-empty, else [`DEFAULT_DATA_DIR`].
pub fn data_dir_from(camdeck_home: Option<OsString>) -> PathBuf {
    match camdeck_home {
        Some(h) if !h.is_empty() => PathBuf::from(h),
        _ => PathBuf::from(DEFAULT_DATA_DIR),
    }
}

/// `<DataDir>\spike-s1`, with `media\`, `reports\` and `tmp\` created and writable.
pub fn s1_dir() -> Result<PathBuf> {
    let dir = data_dir_from(std::env::var_os("CAMDECK_HOME")).join("spike-s1");
    for sub in ["media", "reports", "tmp"] {
        ensure_writable(&dir.join(sub))?;
    }
    Ok(dir)
}

/// `create_dir_all` plus create/delete of a probe file. The error text contains the path.
pub fn ensure_writable(dir: &Path) -> Result<()> {
    let fail = |e: std::io::Error| anyhow::anyhow!("{}: {e}", dir.display());
    std::fs::create_dir_all(dir).map_err(fail)?;
    let probe = dir.join(format!(".s1-probe-{}", std::process::id()));
    std::fs::write(&probe, b"probe").map_err(fail)?;
    std::fs::remove_file(&probe).map_err(fail)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_root() -> PathBuf {
        let t = s1_dir().expect("s1 dir").join("tmp");
        std::fs::create_dir_all(&t).unwrap();
        t
    }

    #[test]
    fn env_overrides_default() {
        assert_eq!(data_dir_from(Some(r"E:\x".into())), PathBuf::from(r"E:\x"));
    }

    #[test]
    fn default_is_on_e() {
        let want = PathBuf::from(r"E:\Applications\CamDeck\data");
        assert_eq!(data_dir_from(None), want);
        assert_eq!(data_dir_from(Some("".into())), want);
    }

    #[test]
    fn unwritable_dir_errors_with_path() {
        let d = tempfile::Builder::new()
            .prefix("dd-")
            .tempdir_in(tmp_root())
            .unwrap();
        let blocker = d.path().join("blocker");
        std::fs::write(&blocker, b"x").unwrap();
        let err = ensure_writable(&blocker.join("sub")).unwrap_err();
        assert!(format!("{err:#}").contains("blocker"), "{err:#}");
    }

    #[test]
    fn writable_dir_ok_and_leaves_no_probe_file() {
        let d = tempfile::Builder::new()
            .prefix("dd-")
            .tempdir_in(tmp_root())
            .unwrap();
        ensure_writable(d.path()).unwrap();
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 0);
    }
}
