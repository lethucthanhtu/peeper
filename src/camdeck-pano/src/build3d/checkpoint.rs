//! One checkpoint file per finished stage, so a stopped build resumes where it was.
//!
//! A checkpoint is `<work>/checkpoints/NN-<stage>.json` and holds the stage's output together
//! with a key made of a fingerprint of the input it was computed from, the build's resolution
//! and the stage's version ([`checkpoint_key`]). It is written atomically, and one that
//! is missing, unreadable, from another format version or saved under another key is ignored:
//! the stage simply runs again.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::atomic::write_atomic;
use crate::protocol::build3d::{CHECKPOINT_DIR, Resolution};

/// The checkpoint file format version.
const FORMAT: u32 = 1;

#[derive(Serialize, Deserialize)]
struct Record {
    v: u32,
    stage: String,
    input: String,
    data: Value,
}

/// The checkpoints of one work folder.
#[derive(Clone, Debug)]
pub struct Checkpoints {
    dir: PathBuf,
}

impl Checkpoints {
    /// The checkpoints under `work`.
    pub fn new(work: &Path) -> Self {
        Self {
            dir: work.join(CHECKPOINT_DIR),
        }
    }

    /// The file of stage number `index` (from 0) named `stage`.
    pub fn path(&self, index: usize, stage: &str) -> PathBuf {
        self.dir.join(format!("{:02}-{stage}.json", index + 1))
    }

    /// The saved output of a stage, if it was saved under `key` (see [`checkpoint_key`]).
    pub fn load(&self, index: usize, stage: &str, key: &str) -> Option<Value> {
        let bytes = std::fs::read(self.path(index, stage)).ok()?;
        let record: Record = serde_json::from_slice(&bytes).ok()?;
        (record.v == FORMAT && record.stage == stage && record.input == key).then_some(record.data)
    }

    /// Saves a stage's output atomically.
    pub fn save(&self, index: usize, stage: &str, key: &str, data: &Value) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let record = Record {
            v: FORMAT,
            stage: stage.to_owned(),
            input: key.to_owned(),
            data: data.clone(),
        };
        let bytes = serde_json::to_vec(&record).map_err(std::io::Error::other)?;
        write_atomic(&self.path(index, stage), &bytes)
    }
}

/// The key a stage's checkpoint is saved under. A checkpoint is reused only for the same input,
/// the same resolution (a half-resolution result is not a full-resolution one) and the same
/// stage version (a changed algorithm must not reuse old data).
pub fn checkpoint_key(input: &Value, resolution: Resolution, stage_version: u32) -> String {
    let resolution = match resolution {
        Resolution::Full => "full",
        Resolution::Half => "half",
    };
    format!("{}-{resolution}-v{stage_version}", fingerprint(input))
}

/// A stable fingerprint of a stage input (64-bit FNV-1a of its JSON text, in hex).
pub fn fingerprint(value: &Value) -> String {
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0100_0000_01b3;
    let text = value.to_string();
    let hash = text
        .bytes()
        .fold(OFFSET, |h, b| (h ^ u64::from(b)).wrapping_mul(PRIME));
    format!("{hash:016x}")
}

#[cfg(test)]
mod tests;
