//! Where the site map lives on disk: `site.json` and the temporary stills of a build.
//!
//! Both sit behind traits so the runner is tested with in-memory fakes. The file system versions
//! write under `<DataDir>/sitemap` only.

use std::io;
use std::path::{Path, PathBuf};

use camdeck_config::atomic::write_atomic;
use camdeck_sitemap::CameraKey;
use camdeck_sitemap::model::{FileError, Opened, SiteFile};
use sha2::{Digest, Sha256};

/// Name of the folder under the data directory.
pub(super) const DIR: &str = "sitemap";
/// Name of the site file.
const SITE_FILE: &str = "site.json";
/// Name of the folder that holds the temporary stills of a build.
const STILLS_DIR: &str = "stills";

/// Why a file of the site map (`site.json` or `scans.json`) could not be read or written.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// The disk refused.
    #[error("site map file: {0}")]
    Io(#[from] io::Error),
    /// The file is not one this app can open.
    #[error("{0}")]
    Format(#[from] FileError),
    /// The content serialised to nothing, so writing it would destroy the old file.
    #[error("the site map could not be serialised")]
    Empty,
}

/// Reads and writes the site file.
pub trait SiteStore: Send + Sync {
    /// The saved map, or `None` when there is no file yet.
    fn load(&self) -> Result<Option<Opened<SiteFile>>, StoreError>;
    /// Replaces the saved map. Either the old or the new file is on disk afterwards, never a mix.
    fn save(&self, site: &SiteFile) -> Result<(), StoreError>;
}

/// Holds the stills of a running build; they are deleted when the build ends or is cancelled.
pub trait StillStore: Send + Sync {
    /// Keeps still number `index` of `cam`.
    fn put(&self, cam: &CameraKey, index: u8, jpeg: &[u8]) -> io::Result<()>;
    /// The stills of `cam`, in the order they were taken.
    fn get(&self, cam: &CameraKey) -> Vec<Vec<u8>>;
    /// The stills of `cam` with the number each was taken as, which is how two cameras' stills of
    /// the same moment are lined up. A still that could not be grabbed leaves a gap in the numbers.
    /// The default numbers `get` from 0, which is right when nothing was missed.
    fn get_numbered(&self, cam: &CameraKey) -> Vec<(u8, Vec<u8>)> {
        (0..).zip(self.get(cam)).collect()
    }
    /// Deletes every still of every camera.
    fn clear(&self) -> io::Result<()>;
}

/// The site file at `<DataDir>/sitemap/site.json`.
pub struct FsSiteStore {
    path: PathBuf,
}

impl FsSiteStore {
    /// A store for the site file under `data_root`.
    pub fn new(data_root: &Path) -> Self {
        Self {
            path: data_root.join(DIR).join(SITE_FILE),
        }
    }
}

impl SiteStore for FsSiteStore {
    fn load(&self) -> Result<Option<Opened<SiteFile>>, StoreError> {
        match std::fs::read(&self.path) {
            Ok(bytes) => Ok(Some(SiteFile::from_bytes(&bytes)?)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    fn save(&self, site: &SiteFile) -> Result<(), StoreError> {
        replace(&self.path, &site.to_bytes()?)
    }
}

/// Replaces the file at `path` with `bytes` (temp file, fsync, rename), making its folder when
/// needed. Empty bytes are refused so a bug upstream can never replace a good file with nothing.
pub(super) fn replace(path: &Path, bytes: &[u8]) -> Result<(), StoreError> {
    if bytes.is_empty() {
        return Err(StoreError::Empty);
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    Ok(write_atomic(path, bytes)?)
}

/// The stills under `<DataDir>/sitemap/stills`, one file per still. File names are a hash of the
/// camera key, so no camera id appears on disk.
pub struct FsStillStore {
    dir: PathBuf,
}

impl FsStillStore {
    /// A store under `data_root`.
    pub fn new(data_root: &Path) -> Self {
        Self {
            dir: data_root.join(DIR).join(STILLS_DIR),
        }
    }

    fn prefix(cam: &CameraKey) -> String {
        let digest = Sha256::digest(cam.0.as_bytes());
        hex::encode(&digest[..8])
    }
}

impl StillStore for FsStillStore {
    fn put(&self, cam: &CameraKey, index: u8, jpeg: &[u8]) -> io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let name = format!("{}-{index:02}.jpg", Self::prefix(cam));
        std::fs::write(self.dir.join(name), jpeg)
    }

    fn get(&self, cam: &CameraKey) -> Vec<Vec<u8>> {
        let prefix = Self::prefix(cam);
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        let mut files: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with(&prefix))
            })
            .collect();
        files.sort();
        files
            .into_iter()
            .filter_map(|p| std::fs::read(p).ok())
            .collect()
    }

    fn get_numbered(&self, cam: &CameraKey) -> Vec<(u8, Vec<u8>)> {
        let prefix = Self::prefix(cam);
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        let mut found: Vec<(u8, Vec<u8>)> = entries
            .filter_map(Result::ok)
            .filter_map(|e| {
                let name = e.file_name().into_string().ok()?;
                let number = name
                    .strip_prefix(&prefix)?
                    .strip_prefix('-')?
                    .strip_suffix(".jpg")?;
                Some((number.parse().ok()?, std::fs::read(e.path()).ok()?))
            })
            .collect();
        found.sort_by_key(|(n, _)| *n);
        found
    }

    fn clear(&self) -> io::Result<()> {
        match std::fs::remove_dir_all(&self.dir) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
}
