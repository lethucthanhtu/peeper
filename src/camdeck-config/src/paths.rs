//! DataDir resolution and file locations.
//!
//! All runtime data lives under one root (arch §6.1): `CAMDECK_HOME` if set and non-empty,
//! else `<install dir>\data`. There is no fallback to `%APPDATA%` or any other C: location.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

/// The resolved data directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataDir {
    root: PathBuf,
}

/// `<DataDir>` cannot be created or written. The UI shows `path` and exits.
#[derive(Debug, thiserror::Error)]
#[error("data directory {} is not writable: {source}", path.display())]
pub struct DataDirError {
    pub path: PathBuf,
    #[source]
    pub source: io::Error,
}

impl DataDir {
    /// `env_home` is the value of `CAMDECK_HOME`; `exe_dir` is the folder of the executable.
    pub fn resolve(env_home: Option<OsString>, exe_dir: &Path) -> DataDir {
        let root = match env_home {
            Some(h) if !h.is_empty() => PathBuf::from(h),
            _ => exe_dir.join("data"),
        };
        DataDir { root }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Creates the directory, then writes and deletes `.write-test`.
    pub fn ensure_writable(&self) -> Result<(), DataDirError> {
        let err = |source| DataDirError {
            path: self.root.clone(),
            source,
        };
        std::fs::create_dir_all(&self.root).map_err(err)?;
        let probe = self.root.join(".write-test");
        std::fs::write(&probe, b"ok").map_err(err)?;
        std::fs::remove_file(&probe).map_err(err)
    }

    pub fn config(&self) -> PathBuf {
        self.root.join("config.toml")
    }

    pub fn layout(&self) -> PathBuf {
        self.root.join("layout.toml")
    }

    pub fn import_done(&self) -> PathBuf {
        self.root.join("import-done.toml")
    }

    pub fn logs(&self) -> PathBuf {
        self.root.join("logs")
    }

    pub fn bridge_data(&self, id: &str) -> PathBuf {
        self.root.join("bridges").join(id)
    }

    pub fn snapshots_default(&self) -> PathBuf {
        self.root.join("snapshots")
    }

    /// Where recordings go until the user picks a folder: apart from the snapshots.
    pub fn recordings_default(&self) -> PathBuf {
        self.root.join("recordings")
    }

    /// Exists while the GPU detection model loads, so a native crash there is noticed at the
    /// next start (ADR-0030).
    pub fn detect_gpu_marker(&self) -> PathBuf {
        self.root.join("detect-gpu-loading.marker")
    }

    /// Directory for toast notification images (one file per alarm).
    /// Files are named after a hash of the alarm id and hold a downscaled JPEG.
    pub fn toast_cache(&self) -> PathBuf {
        self.root.join("toast-cache")
    }

    /// PTZ panorama scans, one `<scan id>` folder each with `scan.json` and `frames/`
    /// (ADR-0046).
    pub fn scans(&self) -> PathBuf {
        self.root.join("scans")
    }

    /// Directory for locally captured PTZ preset thumbnails.
    /// Subdirectories and files are named after hashes of the device and preset ids
    /// and hold downscaled JPEGs.
    pub fn preset_thumbs(&self) -> PathBuf {
        self.root.join("preset-thumbs")
    }

    /// Last-seen marker for notifications: unix seconds, rewritten every 10 s while
    /// Peeper runs and once more on a clean exit. Events between this time and start-up
    /// count as missed.
    pub fn notify_seen(&self) -> PathBuf {
        self.root.join("notify-seen")
    }

    /// First 16 hex chars of sha256 of the canonical, lowercased root path.
    /// Used for the single-instance mutex and window class names.
    pub fn canonical_hash16(&self) -> String {
        let canonical = std::fs::canonicalize(&self.root).unwrap_or_else(|_| self.root.clone());
        let s = canonical.to_string_lossy();
        let s = s.strip_prefix(r"\\?\").unwrap_or(&s).to_lowercase();
        let digest = Sha256::digest(s.as_bytes());
        let mut hex = hex::encode(digest);
        hex.truncate(16);
        hex
    }
}

/// `p` with doubled folder separators collapsed to one (`E:\\a\\b` becomes `E:\a\b`). A leading
/// pair of separators (a network share `\\nas`, `//nas`, or a `\\?\` path) is kept exactly as
/// written; any further separators straight after it are dropped (`\\\\nas` becomes `\\nas`).
/// Each kept separator keeps its own kind; `\` and `/` are not converted.
pub fn collapse_separators(p: &Path) -> PathBuf {
    let Some(s) = p.to_str() else {
        return p.to_path_buf();
    };
    let sep = |c: char| c == '\\' || c == '/';
    let mut chars = s.chars();
    let lead = match (chars.next(), chars.next()) {
        (Some(a), Some(b)) if sep(a) && sep(b) => 2,
        _ => 0,
    };
    let mut out = String::with_capacity(s.len());
    out.push_str(&s[..lead]);
    let mut prev_sep = lead > 0;
    for c in s[lead..].chars() {
        if sep(c) && prev_sep {
            continue;
        }
        prev_sep = sep(c);
        out.push(c);
    }
    PathBuf::from(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn collapse_separators_turns_doubled_backslashes_into_one() {
        // Compare the text: `Path` equality ignores repeated separators.
        let c = |s: &str| collapse_separators(Path::new(s)).into_os_string();
        assert_eq!(
            c(r"E:\\Media\\captrue"),
            std::ffi::OsString::from(r"E:\Media\captrue")
        );
        assert_eq!(
            c(r"E:\\\\Media\\\x\\"),
            std::ffi::OsString::from(r"E:\Media\x\")
        );
        assert_eq!(c("E:/Media//x"), std::ffi::OsString::from("E:/Media/x"));
        assert_eq!(
            c(r"E:\Media\x"),
            std::ffi::OsString::from(r"E:\Media\x"),
            "already clean"
        );
        assert_eq!(
            c(r"\\nas\\share\cam"),
            std::ffi::OsString::from(r"\\nas\share\cam"),
            "share kept"
        );
        assert_eq!(
            c(r"\\?\E:\\x"),
            std::ffi::OsString::from(r"\\?\E:\x"),
            "verbatim kept"
        );
    }

    #[test]
    fn collapse_separators_keeps_a_share_prefix_and_collapses_after_it() {
        let c = |s: &str| collapse_separators(Path::new(s)).into_os_string();
        let s = |s: &str| std::ffi::OsString::from(s);
        assert_eq!(c(r"\\\\nas\\share"), s(r"\\nas\share"), "escaped share");
        assert_eq!(c("//nas//share"), s("//nas/share"), "forward-slash share");
        assert_eq!(c(""), s(""), "empty");
        assert_eq!(c(r"E:\/Media/\x"), s(r"E:\Media/x"), "mixed separators");
    }

    #[test]
    fn data_dir_prefers_env_then_install_data() {
        assert_eq!(
            DataDir::resolve(Some("E:\\x".into()), Path::new("E:\\App")).root(),
            Path::new("E:\\x")
        );
        assert_eq!(
            DataDir::resolve(None, Path::new("E:\\Applications\\CamDeck")).root(),
            Path::new("E:\\Applications\\CamDeck\\data")
        );
        assert_eq!(
            DataDir::resolve(Some("".into()), Path::new("E:\\App")).root(),
            Path::new("E:\\App\\data")
        );
    }

    #[test]
    fn unwritable_data_dir_reports_path() {
        // A path whose parent is a regular file cannot be created.
        let f = tempfile::NamedTempFile::new().unwrap();
        let d = DataDir::resolve(Some(f.path().join("data").into()), Path::new("E:\\unused"));
        let e = d.ensure_writable().unwrap_err();
        assert_eq!(e.path, f.path().join("data"));
    }

    #[test]
    fn writable_data_dir_leaves_no_probe_file() {
        let t = tempfile::tempdir().unwrap();
        let d = DataDir::resolve(Some(t.path().join("data").into()), Path::new("E:\\unused"));
        d.ensure_writable().unwrap();
        assert!(d.root().is_dir());
        assert!(!d.root().join(".write-test").exists());
    }

    #[test]
    fn accessors_live_under_root() {
        let d = DataDir::resolve(Some("E:\\x".into()), Path::new("E:\\unused"));
        assert_eq!(d.config(), Path::new("E:\\x\\config.toml"));
        assert_eq!(d.layout(), Path::new("E:\\x\\layout.toml"));
        assert_eq!(d.import_done(), Path::new("E:\\x\\import-done.toml"));
        assert_eq!(d.logs(), Path::new("E:\\x\\logs"));
        assert_eq!(d.bridge_data("fake"), Path::new("E:\\x\\bridges\\fake"));
        assert_eq!(d.snapshots_default(), Path::new("E:\\x\\snapshots"));
        assert_eq!(d.recordings_default(), Path::new("E:\\x\\recordings"));
        assert_eq!(
            d.detect_gpu_marker(),
            Path::new("E:\\x\\detect-gpu-loading.marker")
        );
        assert_eq!(d.preset_thumbs(), Path::new("E:\\x\\preset-thumbs"));
    }

    #[test]
    fn preset_thumbs_lives_under_root() {
        let d = DataDir::resolve(Some("E:\\data-root".into()), Path::new("E:\\unused"));
        let p = d.preset_thumbs();
        assert_eq!(p, Path::new("E:\\data-root\\preset-thumbs"));
        assert!(p.starts_with(d.root()));
    }

    #[test]
    fn hash16_is_stable_and_case_insensitive() {
        let a = DataDir::resolve(Some("E:\\NoSuch\\CamDeck".into()), Path::new("E:\\u"));
        let b = DataDir::resolve(Some("e:\\nosuch\\camdeck".into()), Path::new("E:\\u"));
        let h = a.canonical_hash16();
        assert_eq!(h.len(), 16);
        assert!(h.chars().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(h, b.canonical_hash16());
    }
}
