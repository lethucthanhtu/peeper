//! Shared plumbing of the two files: version check, unknown-field tolerance, map encoding.

use std::collections::BTreeMap;
use std::fmt;

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::key::{CameraKey, ViewKey};

/// A file that was opened, and whether it may be written back.
#[derive(Clone, Debug, PartialEq)]
pub struct Opened<F> {
    /// The parsed file.
    pub file: F,
    /// True when the file is from a newer version of the app: show it, but never overwrite it.
    pub read_only: bool,
}

/// Why a file could not be opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileError {
    /// The bytes are not JSON of the expected shape (the text names the field, never the data).
    Malformed(String),
    /// There is no numeric `version` field.
    MissingVersion,
    /// A version this app never wrote (0).
    UnsupportedVersion(u64),
    /// A newer file whose shape this build cannot read at all.
    TooNew {
        /// The version found in the file.
        found: u32,
    },
}

impl fmt::Display for FileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Malformed(why) => write!(f, "file is not valid: {why}"),
            Self::MissingVersion => write!(f, "file has no version"),
            Self::UnsupportedVersion(v) => write!(f, "file version {v} is not supported"),
            Self::TooNew { found } => {
                write!(f, "file version {found} is newer than this app can read")
            }
        }
    }
}

impl std::error::Error for FileError {}

/// A file type with a format version.
pub(super) trait Versioned: Serialize + DeserializeOwned {
    /// The version this build writes.
    const VERSION: u32;
}

/// Serialise. Cannot fail for these types (every map is stored as a list of pairs); should it
/// ever, the empty result fails to open again instead of passing for a valid file.
pub(super) fn encode<F: Versioned>(file: &F) -> Vec<u8> {
    serde_json::to_vec(file).unwrap_or_default()
}

/// Parse, checking the version first so a newer file is tolerated where it is still readable.
pub(super) fn decode<F: Versioned>(bytes: &[u8]) -> Result<Opened<F>, FileError> {
    let value: Value =
        serde_json::from_slice(bytes).map_err(|e| FileError::Malformed(e.to_string()))?;
    let found = value
        .get("version")
        .and_then(Value::as_u64)
        .ok_or(FileError::MissingVersion)?;
    if found == 0 {
        return Err(FileError::UnsupportedVersion(found));
    }
    let found = u32::try_from(found).unwrap_or(u32::MAX);
    let newer = found > F::VERSION;
    let file = serde_json::from_value::<F>(value).map_err(|e| {
        if newer {
            FileError::TooNew { found }
        } else {
            FileError::Malformed(e.to_string())
        }
    })?;
    Ok(Opened {
        file,
        read_only: newer,
    })
}

/// Move every entry of camera `old` to camera `new`, view by view. When `new` already has the
/// view, `merge(existing, moved)` decides what is kept.
pub(super) fn rekey_map<V>(
    map: &mut BTreeMap<ViewKey, V>,
    old: &CameraKey,
    new: &CameraKey,
    merge: impl Fn(&mut V, V),
) {
    if old == new {
        return;
    }
    let moved: Vec<ViewKey> = map.keys().filter(|k| k.camera == *old).cloned().collect();
    for key in moved {
        let Some(value) = map.remove(&key) else {
            continue;
        };
        let target = ViewKey {
            camera: new.clone(),
            view: key.view,
        };
        match map.get_mut(&target) {
            Some(existing) => merge(existing, value),
            None => {
                map.insert(target, value);
            }
        }
    }
}

/// serde adapter: a map with struct keys stored as a JSON list of `[key, value]` pairs (JSON
/// object keys must be strings).
pub(super) mod pairs {
    use std::collections::BTreeMap;

    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    /// Write the map as a sequence of pairs.
    pub fn serialize<K, V, S>(map: &BTreeMap<K, V>, serializer: S) -> Result<S::Ok, S::Error>
    where
        K: Serialize,
        V: Serialize,
        S: Serializer,
    {
        serializer.collect_seq(map.iter())
    }

    /// Read a sequence of pairs; a repeated key keeps the last value.
    pub fn deserialize<'de, K, V, D>(deserializer: D) -> Result<BTreeMap<K, V>, D::Error>
    where
        K: Deserialize<'de> + Ord,
        V: Deserialize<'de>,
        D: Deserializer<'de>,
    {
        Ok(Vec::<(K, V)>::deserialize(deserializer)?
            .into_iter()
            .collect())
    }
}
