//! Atomic file writes.
//!
//! `<path>.tmp` + `sync_all` + `std::fs::rename`. On Windows `rename` is
//! `MoveFileExW(MOVEFILE_REPLACE_EXISTING)`, atomic for a same-volume replace (arch §6.1,
//! ADR-0008), so this crate needs no `unsafe`.

use std::ffi::OsString;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// `<path>.<16 random hex>.tmp`: unpredictable, so nobody can plant a file or link at the name
/// before the write (CWE-377).
fn tmp_path(path: &Path) -> io::Result<PathBuf> {
    let mut random = [0u8; 8];
    getrandom::fill(&mut random)
        .map_err(|e| io::Error::other(format!("temp name entropy: {e}")))?;
    let mut tmp: OsString = path.as_os_str().to_owned();
    tmp.push(format!(".{}.tmp", hex::encode(random)));
    Ok(PathBuf::from(tmp))
}

/// Creates a new file at a fresh temp name next to `path`; never opens an existing one.
fn create_tmp(path: &Path) -> io::Result<(std::fs::File, PathBuf)> {
    let mut last = None;
    for _ in 0..8 {
        let tmp = tmp_path(path)?;
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
        {
            Ok(f) => return Ok((f, tmp)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => last = Some(e),
            Err(e) => return Err(e),
        }
    }
    Err(last.unwrap_or_else(|| io::Error::other("no free temp name")))
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let (mut f, tmp) = create_tmp(path)?;
    let result = (|| {
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_existing_file_and_leaves_no_tmp() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("config.toml");
        write_atomic(&p, b"one").unwrap();
        write_atomic(&p, b"two").unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"two");
        let names: Vec<_> = std::fs::read_dir(t.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, vec![OsString::from("config.toml")]);
    }

    #[test]
    fn a_stale_predictable_tmp_is_neither_followed_nor_clobbered() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("config.toml");
        let stale = t.path().join("config.toml.tmp");
        std::fs::write(&stale, b"planted").unwrap();
        write_atomic(&p, b"real").unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"real");
        assert_eq!(std::fs::read(&stale).unwrap(), b"planted");
    }

    #[test]
    fn the_tmp_name_is_random_and_a_failed_write_cleans_up() {
        let a = tmp_path(Path::new("x/config.toml")).unwrap();
        let b = tmp_path(Path::new("x/config.toml")).unwrap();
        assert_ne!(a, b);
        // The target is a directory, so the rename fails and the temp file must not stay.
        let t = tempfile::tempdir().unwrap();
        let dir_target = t.path().join("sub");
        std::fs::create_dir(&dir_target).unwrap();
        assert!(write_atomic(&dir_target, b"data").is_err());
        let left: Vec<_> = std::fs::read_dir(t.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(left, vec![OsString::from("sub")]);
    }
}
