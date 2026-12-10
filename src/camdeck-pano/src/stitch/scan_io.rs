//! Reading and writing inside one scan folder. This is the only module of the stitcher that
//! touches the file system, and it refuses any path that leaves the folder.

use std::io::Write;
use std::path::{Component, Path, PathBuf};

use image::RgbImage;

use super::StitchError;
use crate::manifest::ScanManifest;

/// The manifest file name.
pub const MANIFEST_FILE: &str = "scan.json";

/// A scan folder that exists and is a directory.
#[derive(Clone, Debug)]
pub struct ScanDir {
    root: PathBuf,
}

impl ScanDir {
    /// Opens `path`; `BadScan` when it is not a directory.
    pub fn open(path: &Path) -> Result<Self, StitchError> {
        let root = path
            .canonicalize()
            .map_err(|e| StitchError::BadScan(format!("scan folder is not readable: {e}")))?;
        if !root.is_dir() {
            return Err(StitchError::BadScan("scan path is not a folder".into()));
        }
        Ok(Self { root })
    }

    /// Reads `scan.json`.
    pub fn manifest(&self) -> Result<ScanManifest, StitchError> {
        let text = std::fs::read_to_string(self.root.join(MANIFEST_FILE))?;
        Ok(ScanManifest::from_json(&text)?)
    }

    /// The absolute path of a file named relative to the folder. Absolute paths, `..`, drive
    /// prefixes and links that lead outside the folder are refused.
    pub fn resolve(&self, relative: &str) -> Result<PathBuf, StitchError> {
        let rel = Path::new(relative);
        let plain = rel.components().all(|c| matches!(c, Component::Normal(_)));
        if relative.is_empty() || !plain {
            return Err(StitchError::BadScan(format!(
                "path {relative:?} is not inside the scan folder"
            )));
        }
        let full = self.root.join(rel);
        let real = full
            .canonicalize()
            .map_err(|e| StitchError::BadScan(format!("cannot read {relative:?}: {e}")))?;
        if !real.starts_with(&self.root) {
            return Err(StitchError::BadScan(format!(
                "path {relative:?} leaves the scan folder"
            )));
        }
        Ok(real)
    }

    /// Decodes a picture of the folder.
    pub fn read_image(&self, relative: &str) -> Result<RgbImage, StitchError> {
        Ok(image::open(self.resolve(relative)?)?.to_rgb8())
    }

    /// Writes `bytes` to `relative` through a temporary file and a rename, so a reader never
    /// sees half a file.
    pub fn write_atomic(&self, relative: &str, bytes: &[u8]) -> Result<(), StitchError> {
        if Path::new(relative).components().count() != 1 || relative.is_empty() {
            return Err(StitchError::BadScan(format!(
                "output {relative:?} must be a file name"
            )));
        }
        let target = self.root.join(relative);
        let temp = self.root.join(format!("{relative}.tmp"));
        let mut file = std::fs::File::create(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&temp, &target)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
