//! Reading and writing inside one scan folder. This is the only module of the stitcher that
//! touches the file system, and it refuses any path that leaves the folder.

use std::cell::Cell;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

use image::{ImageReader, RgbImage};

use super::StitchError;
use crate::manifest::ScanManifest;

/// The manifest file name.
pub const MANIFEST_FILE: &str = "scan.json";

/// Largest `scan.json` the helper reads.
pub const MAX_MANIFEST_BYTES: u64 = 4 * 1024 * 1024;

/// Size caps for the pictures of one job. The defaults fit any camera this app supports with
/// room to spare and stop a hostile scan folder from exhausting memory.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Largest width times height of one picture.
    pub max_image_pixels: u64,
    /// Width times height summed over every picture one job decodes.
    pub max_total_pixels: u64,
    /// Decoder allocation cap in bytes for one picture.
    pub max_alloc: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_image_pixels: 25_000_000,
            max_total_pixels: 150_000_000,
            max_alloc: 512 * 1024 * 1024,
        }
    }
}

/// A scan folder that exists and is a directory.
#[derive(Clone, Debug)]
pub struct ScanDir {
    root: PathBuf,
    limits: Limits,
    decoded_pixels: Cell<u64>,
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
        Ok(Self {
            root,
            limits: Limits::default(),
            decoded_pixels: Cell::new(0),
        })
    }

    /// Replaces the size caps (tests use small ones).
    #[cfg(test)]
    pub fn set_limits(&mut self, limits: Limits) {
        self.limits = limits;
    }

    /// Reads `scan.json`.
    pub fn manifest(&self) -> Result<ScanManifest, StitchError> {
        let mut text = String::new();
        std::fs::File::open(self.root.join(MANIFEST_FILE))?
            .take(MAX_MANIFEST_BYTES + 1)
            .read_to_string(&mut text)?;
        if text.len() as u64 > MAX_MANIFEST_BYTES {
            return Err(StitchError::BadScan(format!(
                "{MANIFEST_FILE} is larger than {MAX_MANIFEST_BYTES} bytes"
            )));
        }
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

    /// Decodes a picture of the folder. The size is read from the header first, so a picture
    /// over the caps is refused without being decoded.
    pub fn read_image(&self, relative: &str) -> Result<RgbImage, StitchError> {
        let path = self.resolve(relative)?;
        let (w, h) = ImageReader::open(&path)?
            .with_guessed_format()?
            .into_dimensions()?;
        let pixels = u64::from(w) * u64::from(h);
        if pixels > self.limits.max_image_pixels {
            return Err(StitchError::BadScan(format!(
                "picture {relative:?} has {pixels} pixels, over the {} limit",
                self.limits.max_image_pixels
            )));
        }
        let total = self.decoded_pixels.get().saturating_add(pixels);
        if total > self.limits.max_total_pixels {
            return Err(StitchError::BadScan(format!(
                "the job would decode more than {} pixels in all (pixel budget)",
                self.limits.max_total_pixels
            )));
        }
        self.decoded_pixels.set(total);
        let mut reader = ImageReader::open(&path)?.with_guessed_format()?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(w);
        limits.max_image_height = Some(h);
        limits.max_alloc = Some(self.limits.max_alloc);
        reader.limits(limits);
        Ok(reader.decode()?.to_rgb8())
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
