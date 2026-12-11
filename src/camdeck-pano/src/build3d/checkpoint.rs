//! One checkpoint file per finished stage, so a stopped build resumes where it was.
//!
//! A checkpoint is `<work>/checkpoints/NN-<stage>.json` and holds the stage's output together
//! with a fingerprint of the input it was computed from. It is written atomically, and one that
//! is missing, unreadable, from another format version or from another input is ignored: the
//! stage simply runs again.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::atomic::write_atomic;
use crate::protocol::build3d::CHECKPOINT_DIR;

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

    /// The saved output of a stage, if it was computed from an input with fingerprint `input`.
    pub fn load(&self, index: usize, stage: &str, input: &str) -> Option<Value> {
        let bytes = std::fs::read(self.path(index, stage)).ok()?;
        let record: Record = serde_json::from_slice(&bytes).ok()?;
        (record.v == FORMAT && record.stage == stage && record.input == input)
            .then_some(record.data)
    }

    /// Saves a stage's output atomically.
    pub fn save(
        &self,
        index: usize,
        stage: &str,
        input: &str,
        data: &Value,
    ) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let record = Record {
            v: FORMAT,
            stage: stage.to_owned(),
            input: input.to_owned(),
            data: data.clone(),
        };
        let bytes = serde_json::to_vec(&record).map_err(std::io::Error::other)?;
        write_atomic(&self.path(index, stage), &bytes)
    }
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
