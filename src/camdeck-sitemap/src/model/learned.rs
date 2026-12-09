//! `learned.json`: aggregates that survive a rebuild of the map.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::file::{self, FileError, Opened, Versioned, pairs, rekey_map};
use crate::key::{CameraKey, ViewKey};
use crate::transit::TransitStats;
use crate::zones::Zone;

/// Version of the learned file written by this build.
pub const LEARNED_VERSION: u32 = 1;

/// Running sums of the heights people had in one view: enough for a mean and a spread, no
/// samples, nothing per person.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct HeightAgg {
    /// Heights added.
    pub n: u32,
    /// Sum of the heights, metres.
    pub sum_m: f32,
    /// Sum of the squared heights, square metres.
    pub sum_sq_m2: f32,
}

impl HeightAgg {
    /// Add one observed height in metres (non-finite values are ignored).
    pub fn add(&mut self, height_m: f32) {
        if height_m.is_finite() {
            self.n = self.n.saturating_add(1);
            self.sum_m += height_m;
            self.sum_sq_m2 += height_m * height_m;
        }
    }

    /// Fold another aggregate into this one.
    pub fn merge(&mut self, other: Self) {
        self.n = self.n.saturating_add(other.n);
        self.sum_m += other.sum_m;
        self.sum_sq_m2 += other.sum_sq_m2;
    }
}

/// Everything learned from watching the cameras, as aggregates only.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LearnedFile {
    /// Format version; a value above [`LEARNED_VERSION`] means the file is read-only.
    pub version: u32,
    /// Entry and exit zones per view, in image space.
    #[serde(default, with = "pairs")]
    pub zones: BTreeMap<ViewKey, Vec<Zone>>,
    /// Transit-time histograms per zone pair (no time of day, no per-person rows).
    #[serde(default)]
    pub transits: Vec<TransitStats>,
    /// Running height sums per view.
    #[serde(default, with = "pairs")]
    pub heights: BTreeMap<ViewKey, HeightAgg>,
    /// Fields written by a newer version, kept so they are not lost.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Versioned for LearnedFile {
    const VERSION: u32 = LEARNED_VERSION;
}

impl Default for LearnedFile {
    fn default() -> Self {
        Self::new()
    }
}

impl LearnedFile {
    /// An empty file of the current version.
    pub fn new() -> Self {
        Self {
            version: LEARNED_VERSION,
            zones: BTreeMap::new(),
            transits: Vec::new(),
            heights: BTreeMap::new(),
            extra: Map::new(),
        }
    }

    /// The file as JSON bytes.
    ///
    /// # Errors
    /// [`FileError::Encode`] when serialisation fails; nothing should be written then.
    pub fn to_bytes(&self) -> Result<Vec<u8>, FileError> {
        file::encode(self)
    }

    /// Open a file; a newer version opens read-only.
    pub fn from_bytes(bytes: &[u8]) -> Result<Opened<Self>, FileError> {
        file::decode(bytes)
    }

    /// The canonical key of a camera changed (twin groups): move its views to `new`. Where `new`
    /// already has the view, zones are added together and height sums are merged.
    pub fn rekey(&mut self, old: &CameraKey, new: &CameraKey) {
        rekey_map(&mut self.zones, old, new, |kept, moved| kept.extend(moved));
        rekey_map(&mut self.heights, old, new, |kept, moved| kept.merge(moved));
    }
}
