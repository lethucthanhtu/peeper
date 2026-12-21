//! Where the learned paths live on disk: `learned.json`, behind a trait so the saver is tested
//! with an in-memory fake.

use std::io;
use std::path::{Path, PathBuf};

use camdeck_config::atomic::write_atomic;
use camdeck_sitemap::model::{FileError, LearnedFile, Opened};

/// Why the learned file could not be read, written or deleted.
#[derive(Debug, thiserror::Error)]
pub enum LearnedError {
    /// The disk refused.
    #[error("learned paths file: {0}")]
    Io(#[from] io::Error),
    /// The file is not one this app can open.
    #[error("{0}")]
    Format(#[from] FileError),
    /// The aggregates serialised to nothing, so writing them would destroy the old file.
    #[error("the learned paths could not be serialised")]
    Empty,
}

/// Reads, writes and deletes the learned file.
pub trait LearnedStore {
    /// The saved aggregates, or `None` when there is no file.
    fn load(&self) -> Result<Option<Opened<LearnedFile>>, LearnedError>;
    /// Replaces the file. Either the old or the new one is on disk afterwards, never a mix.
    fn save(&self, file: &LearnedFile) -> Result<(), LearnedError>;
    /// Removes the file; no file is not an error.
    fn delete(&self) -> Result<(), LearnedError>;
}

/// The learned file at one path, normally `<DataDir>/sitemap/learned.json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FsLearnedStore {
    path: PathBuf,
}

impl FsLearnedStore {
    /// A store for the file at `path`; nothing is touched until it is used.
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    /// The file this store reads and writes.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl LearnedStore for FsLearnedStore {
    fn load(&self) -> Result<Option<Opened<LearnedFile>>, LearnedError> {
        match std::fs::read(&self.path) {
            Ok(bytes) => Ok(Some(LearnedFile::from_bytes(&bytes)?)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    fn save(&self, file: &LearnedFile) -> Result<(), LearnedError> {
        let bytes = file.to_bytes()?;
        if bytes.is_empty() {
            return Err(LearnedError::Empty);
        }
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        Ok(write_atomic(&self.path, &bytes)?)
    }

    fn delete(&self) -> Result<(), LearnedError> {
        match std::fs::remove_file(&self.path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }
}
