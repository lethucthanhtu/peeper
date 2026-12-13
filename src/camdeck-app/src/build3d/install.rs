//! Reading and replacing the 2D site file, which is the only file a finished build changes.
//!
//! The runner reads the file before the build (a snapshot) and again before installing; if the
//! two differ the owner edited the map meanwhile and the build is not installed. The install
//! itself is one atomic write, so the file is never half written.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The site file under the data folder; the same file the 2D map saves to.
const SITE_PATH: [&str; 2] = ["sitemap", "site.json"];
/// The build's work folder under the data folder's `sitemap` folder.
const WORK_DIR: [&str; 2] = ["sitemap", "build3d"];

/// Reads and replaces the 2D site file. A trait so the runner's tests need no disk for it.
pub trait SiteInstall: Send + Sync {
    /// The file's bytes, or `None` when there is no site file yet.
    fn current(&self) -> io::Result<Option<Vec<u8>>>;
    /// Replaces the file with `bytes`, atomically.
    fn install(&self, bytes: &[u8]) -> io::Result<()>;
}

/// The site file on disk.
#[derive(Clone, Debug)]
pub struct FsSiteInstall {
    path: PathBuf,
}

impl FsSiteInstall {
    /// The site file under `data_root`.
    pub fn new(data_root: &Path) -> Self {
        Self {
            path: site_path(data_root),
        }
    }

    /// The site file's path, which the helper reads as its request's `site`.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// The 2D site file under `data_root`.
pub fn site_path(data_root: &Path) -> PathBuf {
    SITE_PATH
        .iter()
        .fold(data_root.to_path_buf(), |p, s| p.join(s))
}

/// The work folder of a 3D build under `data_root`; the helper creates it.
pub fn work_dir(data_root: &Path) -> PathBuf {
    WORK_DIR
        .iter()
        .fold(data_root.to_path_buf(), |p, s| p.join(s))
}

/// Deletes the work folder (checkpoints and `result.json`) once its map is installed. Call it
/// only when no helper runs: the next build starts from scratch. A missing folder is fine.
pub fn remove_work(data_root: &Path) -> io::Result<()> {
    match std::fs::remove_dir_all(work_dir(data_root)) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

impl SiteInstall for FsSiteInstall {
    fn current(&self) -> io::Result<Option<Vec<u8>>> {
        match std::fs::read(&self.path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn install(&self, bytes: &[u8]) -> io::Result<()> {
        if bytes.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "an empty site file would erase the map",
            ));
        }
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        camdeck_config::atomic::write_atomic(&self.path, bytes)
    }
}

/// Reads the 2D site file on disk but keeps what a build installs in memory, so the app can
/// write it through its ordered save queue rather than beside it.
#[derive(Debug)]
pub struct StagedInstall {
    disk: FsSiteInstall,
    staged: Mutex<Option<Vec<u8>>>,
}

impl StagedInstall {
    /// Reads the site file under `data_root`; installs nothing on disk.
    pub fn new(data_root: &Path) -> Self {
        Self {
            disk: FsSiteInstall::new(data_root),
            staged: Mutex::new(None),
        }
    }

    /// The bytes the build installed, once.
    pub fn take(&self) -> Option<Vec<u8>> {
        self.staged.lock().unwrap_or_else(|e| e.into_inner()).take()
    }
}

impl SiteInstall for StagedInstall {
    fn current(&self) -> io::Result<Option<Vec<u8>>> {
        self.disk.current()
    }

    fn install(&self, bytes: &[u8]) -> io::Result<()> {
        *self.staged.lock().unwrap_or_else(|e| e.into_inner()) = Some(bytes.to_vec());
        Ok(())
    }
}

#[cfg(test)]
mod tests;
