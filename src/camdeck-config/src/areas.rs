//! User-defined camera areas (ADR-0060) and pure name-based area suggestions.
//!
//! An [`Area`] groups cameras by physical location (for example "Garden" or "Front yard").
//! It is distinct from [`crate::model::PresetArea`] / `DetectionArea` (motion-detection grid
//! masks). Each camera belongs to at most one area, in the user's chosen order.

use std::collections::{BTreeMap, HashSet};

use camdeck_core::ids::DeviceId;
use serde::{Deserialize, Serialize};

/// Maximum length of an area name in Unicode scalar values.
pub const MAX_AREA_NAME_CHARS: usize = 64;

/// One user-defined camera area persisted in `<DataDir>\config.toml` (ADR-0060).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Area {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub cameras: Vec<DeviceId>,
}

/// Cleans a user-entered area name: drops control characters, collapses interior whitespace,
/// trims leading/trailing whitespace, and caps length at [`MAX_AREA_NAME_CHARS`].
/// Returns `None` when the cleaned name is empty.
#[must_use]
pub fn clean_area_name(raw: &str) -> Option<String> {
    let mut out = String::new();
    let mut prev_space = true;
    for ch in raw.chars() {
        if ch.is_whitespace() {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else if !ch.is_control() {
            out.push(ch);
            prev_space = false;
        }
    }
    let trimmed: String = out.trim().chars().take(MAX_AREA_NAME_CHARS).collect();
    let trimmed = trimmed.trim_end().to_owned();
    (!trimmed.is_empty()).then_some(trimmed)
}

/// Enforces all invariants on a list of areas:
/// - blank ids and blank names are dropped,
/// - duplicate area ids keep the first entry,
/// - each `DeviceId` appears at most once across all areas (first area in order wins),
/// - camera order within each area is preserved.
#[must_use]
pub fn sanitize_areas(areas: Vec<Area>) -> Vec<Area> {
    let mut seen_ids: HashSet<String> = HashSet::new();
    let mut seen_cameras: HashSet<DeviceId> = HashSet::new();
    let mut out = Vec::with_capacity(areas.len());

    for area in areas {
        let id = area.id.trim().to_owned();
        if id.is_empty() || !seen_ids.insert(id.clone()) {
            continue;
        }
        let Some(name) = clean_area_name(&area.name) else {
            continue;
        };
        let mut cameras = Vec::with_capacity(area.cameras.len());
        for cam in area.cameras {
            if cam.as_str().trim().is_empty() {
                continue;
            }
            if seen_cameras.insert(cam.clone()) {
                cameras.push(cam);
            }
        }
        out.push(Area { id, name, cameras });
    }
    out
}

/// One camera input to [`suggest_areas`]: canonical device id and display name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CameraNameInput {
    pub id: DeviceId,
    pub name: String,
}

/// A suggested area derived purely from camera name words (no network scan or image analysis).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AreaSuggestion {
    /// Suggested display name (e.g. `"Garden"`).
    pub name: String,
    /// Ordered canonical camera ids to place in the area (always at least 2).
    pub cameras: Vec<DeviceId>,
}

/// Generic camera/vendor/stream words that should never become an area name on their own,
/// and should be stripped when leading or trailing a shared camera-name prefix.
const GENERIC_WORDS: &[&str] = &[
    "cam",
    "camera",
    "cameras",
    "ipc",
    "ip",
    "ipcam",
    "ch",
    "channel",
    "dev",
    "device",
    "ezviz",
    "imou",
    "hikvision",
    "dahua",
    "onvif",
    "rtsp",
    "hd",
    "sd",
    "main",
    "sub",
    "no",
    "num",
    "new",
    "default",
];

fn is_generic_word(lower: &str) -> bool {
    GENERIC_WORDS.contains(&lower)
}

/// Tokenizes a camera name into words, splitting on non-alphanumeric characters and separating
/// trailing ASCII digits attached to a multi-letter word (e.g. `"Garden1"` -> `["Garden", "1"]`).
/// Leading generic camera words (e.g. `"Cam Garden 1"` -> `["Garden", "1"]`) are trimmed when
/// non-generic words follow.
fn tokenize_camera_name(name: &str) -> Vec<String> {
    let mut raw: Vec<String> = Vec::new();
    let mut current = String::new();
    for ch in name.chars() {
        if ch.is_alphanumeric() {
            current.push(ch);
        } else if !current.is_empty() {
            push_split_trailing_digits(&current, &mut raw);
            current.clear();
        }
    }
    if !current.is_empty() {
        push_split_trailing_digits(&current, &mut raw);
    }

    // Drop leading generic words (e.g. "Cam Garden 1" -> "Garden 1").
    let first_non_generic = raw
        .iter()
        .position(|w| !is_generic_word(&w.to_lowercase()))
        .unwrap_or(raw.len());
    raw.drain(..first_non_generic);
    raw
}

fn push_split_trailing_digits(token: &str, out: &mut Vec<String>) {
    let split_idx = token
        .char_indices()
        .rev()
        .take_while(|(_, ch)| ch.is_ascii_digit())
        .last()
        .map(|(i, _)| i);
    if let Some(idx) = split_idx
        && idx > 0
    {
        let head = &token[..idx];
        let tail = &token[idx..];
        // Split only when the prefix is purely alphabetic and at least 2 letters long,
        // so model codes like "H8c" stay intact while "Garden1" / "Sân2" split cleanly.
        if head.chars().count() >= 2 && head.chars().all(char::is_alphabetic) {
            out.push(head.to_owned());
            out.push(tail.to_owned());
            return;
        }
    }
    out.push(token.to_owned());
}

/// Trims trailing generic camera words from a candidate prefix and validates that the remaining
/// words form a meaningful area name (not empty, not purely numeric, at least 2 letters total,
/// and not made solely of generic words).
fn clean_prefix_tokens(tokens: &[String]) -> Option<&[String]> {
    let mut end = tokens.len();
    while end > 0 && is_generic_word(&tokens[end - 1].to_lowercase()) {
        end -= 1;
    }
    let slice = &tokens[..end];
    if slice.is_empty() {
        return None;
    }
    let alpha_count: usize = slice
        .iter()
        .flat_map(|w| w.chars())
        .filter(|ch| ch.is_alphabetic())
        .count();
    if alpha_count < 2 {
        return None;
    }
    if slice.iter().all(|w| is_generic_word(&w.to_lowercase())) {
        return None;
    }
    Some(slice)
}

fn normalized_key(tokens: &[String]) -> String {
    tokens
        .iter()
        .map(|w| w.to_lowercase())
        .collect::<Vec<_>>()
        .join(" ")
}

fn pick_display_name(candidates: &[String]) -> String {
    // Prefer the first spelling that contains an uppercase letter (e.g. "Garden" over "garden"),
    // falling back to the earliest camera's spelling.
    candidates
        .iter()
        .find(|s| s.chars().any(char::is_uppercase))
        .or_else(|| candidates.first())
        .cloned()
        .unwrap_or_default()
}

/// Suggests camera areas purely from shared leading words in camera names
/// (for example `"Garden 1"`, `"Garden 2"` -> `"Garden"`).
///
/// Rules:
/// - Cameras already assigned to any area in `existing_areas` are excluded.
/// - Input cameras are deduplicated by `DeviceId` (preserving first occurrence order).
/// - Longest shared word prefix wins first (so `"Front Yard 1"` + `"Front Yard 2"` and
///   `"Front Porch 1"` + `"Front Porch 2"` produce two specific suggestions rather than one
///   generic `"Front"` suggestion).
/// - Each suggestion contains at least 2 cameras; every camera appears in at most one suggestion.
/// - Suggested names colliding case-insensitively with an existing area name are skipped.
/// - Pure function: deterministic, no I/O, no network calls, no image analysis.
#[must_use]
pub fn suggest_areas(cameras: &[CameraNameInput], existing_areas: &[Area]) -> Vec<AreaSuggestion> {
    let assigned: HashSet<&DeviceId> = existing_areas
        .iter()
        .flat_map(|a| a.cameras.iter())
        .collect();
    let existing_names: HashSet<String> = existing_areas
        .iter()
        .filter_map(|a| clean_area_name(&a.name).map(|n| n.to_lowercase()))
        .collect();

    let mut seen_input: HashSet<&DeviceId> = HashSet::new();
    struct Entry<'a> {
        index: usize,
        id: &'a DeviceId,
        tokens: Vec<String>,
    }
    let entries: Vec<Entry<'_>> = cameras
        .iter()
        .filter(|c| !assigned.contains(&c.id) && seen_input.insert(&c.id))
        .enumerate()
        .map(|(index, c)| Entry {
            index,
            id: &c.id,
            tokens: tokenize_camera_name(&c.name),
        })
        .filter(|e| !e.tokens.is_empty())
        .collect();

    let max_len = entries.iter().map(|e| e.tokens.len()).max().unwrap_or(0);
    if max_len == 0 || entries.len() < 2 {
        return Vec::new();
    }

    let mut claimed = vec![false; entries.len()];
    let mut found: Vec<(usize, AreaSuggestion)> = Vec::new();

    for len in (1..=max_len).rev() {
        // key -> list of (entry_idx, display_name)
        let mut buckets: BTreeMap<String, Vec<(usize, String)>> = BTreeMap::new();
        for (i, entry) in entries.iter().enumerate() {
            if claimed[i] || entry.tokens.len() < len {
                continue;
            }
            let Some(prefix) = clean_prefix_tokens(&entry.tokens[..len]) else {
                continue;
            };
            // Only emit a trimmed prefix when we reach its actual length, so a longer generic
            // suffix doesn't prematurely split a shorter shared prefix across cameras.
            if prefix.len() != len {
                continue;
            }
            let key = normalized_key(prefix);
            if existing_names.contains(&key) {
                continue;
            }
            let Some(display) = clean_area_name(&prefix.join(" ")) else {
                continue;
            };
            buckets.entry(key).or_default().push((i, display));
        }

        struct CandidateGroup {
            first: usize,
            key: String,
            members: Vec<(usize, String)>,
        }

        // Order candidate groups deterministically by earliest camera index, then key.
        let mut groups: Vec<CandidateGroup> = buckets
            .into_iter()
            .filter(|(_, members)| members.len() >= 2)
            .map(|(key, members)| {
                let first = members
                    .iter()
                    .map(|(i, _)| entries[*i].index)
                    .min()
                    .unwrap_or(0);
                CandidateGroup {
                    first,
                    key,
                    members,
                }
            })
            .collect();
        groups.sort_by(|a, b| a.first.cmp(&b.first).then_with(|| a.key.cmp(&b.key)));

        for CandidateGroup { first, members, .. } in groups {
            let still_free: Vec<(usize, String)> =
                members.into_iter().filter(|(i, _)| !claimed[*i]).collect();
            if still_free.len() < 2 {
                continue;
            }
            let spellings: Vec<String> = still_free.iter().map(|(_, s)| s.clone()).collect();
            let name = pick_display_name(&spellings);
            let mut cam_ids = Vec::with_capacity(still_free.len());
            for (i, _) in still_free {
                claimed[i] = true;
                cam_ids.push(entries[i].id.clone());
            }
            found.push((
                first,
                AreaSuggestion {
                    name,
                    cameras: cam_ids,
                },
            ));
        }
    }

    found.sort_by_key(|(first, _)| *first);
    found.into_iter().map(|(_, s)| s).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cam(id: &str, name: &str) -> CameraNameInput {
        CameraNameInput {
            id: DeviceId::new(id),
            name: name.to_owned(),
        }
    }

    #[test]
    fn clean_area_name_trims_collapses_spaces_and_strips_controls() {
        assert_eq!(
            clean_area_name("  Garden \t  East \n "),
            Some("Garden East".into())
        );
        assert_eq!(clean_area_name("Garden\tEast"), Some("Garden East".into()));
        assert_eq!(clean_area_name("Garden\x00East"), Some("GardenEast".into()));
        assert_eq!(clean_area_name("Sân vườn"), Some("Sân vườn".into()));
        assert_eq!(clean_area_name("   \t\r\n  "), None);
        assert_eq!(clean_area_name(""), None);
        let long = "a".repeat(100);
        assert_eq!(
            clean_area_name(&long).unwrap().chars().count(),
            MAX_AREA_NAME_CHARS
        );
    }

    #[test]
    fn sanitize_areas_enforces_unique_ids_names_and_single_area_per_camera() {
        let areas = sanitize_areas(vec![
            Area {
                id: "  ".into(),
                name: "Blank id".into(),
                cameras: vec![DeviceId::new("lan:1")],
            },
            Area {
                id: "area:1".into(),
                name: "  Garden  ".into(),
                cameras: vec![
                    DeviceId::new("lan:1"),
                    DeviceId::new("lan:2"),
                    DeviceId::new("lan:1"), // duplicate in same area
                    DeviceId::new("  "),    // blank id
                ],
            },
            Area {
                id: "area:1".into(), // duplicate area id
                name: "Duplicate id".into(),
                cameras: vec![DeviceId::new("lan:3")],
            },
            Area {
                id: "area:2".into(),
                name: "   ".into(), // blank name
                cameras: vec![DeviceId::new("lan:3")],
            },
            Area {
                id: "area:3".into(),
                name: "Front".into(),
                cameras: vec![
                    DeviceId::new("lan:2"), // already owned by area:1
                    DeviceId::new("lan:3"),
                ],
            },
        ]);

        assert_eq!(
            areas,
            vec![
                Area {
                    id: "area:1".into(),
                    name: "Garden".into(),
                    cameras: vec![DeviceId::new("lan:1"), DeviceId::new("lan:2")],
                },
                Area {
                    id: "area:3".into(),
                    name: "Front".into(),
                    cameras: vec![DeviceId::new("lan:3")],
                },
            ]
        );
    }

    #[test]
    fn suggests_garden_from_numbered_camera_names() {
        let cams = vec![
            cam("lan:1", "Garden 1"),
            cam("lan:2", "Garden 2"),
            cam("lan:3", "Garage"),
        ];
        let out = suggest_areas(&cams, &[]);
        assert_eq!(
            out,
            vec![AreaSuggestion {
                name: "Garden".into(),
                cameras: vec![DeviceId::new("lan:1"), DeviceId::new("lan:2")],
            }]
        );
    }

    #[test]
    fn suggests_from_attached_trailing_digits_and_punctuation() {
        let cams = vec![
            cam("lan:1", "Garden1"),
            cam("lan:2", "Garden2"),
            cam("lan:3", "Porch - Left"),
            cam("lan:4", "Porch_Right"),
        ];
        let out = suggest_areas(&cams, &[]);
        assert_eq!(
            out,
            vec![
                AreaSuggestion {
                    name: "Garden".into(),
                    cameras: vec![DeviceId::new("lan:1"), DeviceId::new("lan:2")],
                },
                AreaSuggestion {
                    name: "Porch".into(),
                    cameras: vec![DeviceId::new("lan:3"), DeviceId::new("lan:4")],
                },
            ]
        );
    }

    #[test]
    fn prefers_longer_specific_prefixes_over_shared_first_word() {
        let cams = vec![
            cam("lan:1", "Front Yard 1"),
            cam("lan:2", "Front Yard 2"),
            cam("lan:3", "Front Porch 1"),
            cam("lan:4", "Front Porch 2"),
        ];
        let out = suggest_areas(&cams, &[]);
        assert_eq!(
            out,
            vec![
                AreaSuggestion {
                    name: "Front Yard".into(),
                    cameras: vec![DeviceId::new("lan:1"), DeviceId::new("lan:2")],
                },
                AreaSuggestion {
                    name: "Front Porch".into(),
                    cameras: vec![DeviceId::new("lan:3"), DeviceId::new("lan:4")],
                },
            ]
        );
    }

    #[test]
    fn supports_vietnamese_diacritics_and_multiword_places() {
        let cams = vec![
            cam("lan:1", "Sân vườn 1"),
            cam("lan:2", "Sân vườn 2"),
            cam("lan:3", "Cổng trước - Trái"),
            cam("lan:4", "Cổng trước - Phải"),
        ];
        let out = suggest_areas(&cams, &[]);
        assert_eq!(
            out,
            vec![
                AreaSuggestion {
                    name: "Sân vườn".into(),
                    cameras: vec![DeviceId::new("lan:1"), DeviceId::new("lan:2")],
                },
                AreaSuggestion {
                    name: "Cổng trước".into(),
                    cameras: vec![DeviceId::new("lan:3"), DeviceId::new("lan:4")],
                },
            ]
        );
    }

    #[test]
    fn strips_generic_camera_words_and_refuses_generic_only_suggestions() {
        let cams = vec![
            cam("lan:1", "Camera 1"),
            cam("lan:2", "Camera 2"),
            cam("lan:3", "EZVIZ 1"),
            cam("lan:4", "EZVIZ 2"),
            cam("lan:5", "Cam Garden 1"),
            cam("lan:6", "Cam Garden 2"),
            cam("lan:7", "Backyard Cam 1"),
            cam("lan:8", "Backyard Cam 2"),
        ];
        let out = suggest_areas(&cams, &[]);
        assert_eq!(
            out,
            vec![
                AreaSuggestion {
                    name: "Garden".into(),
                    cameras: vec![DeviceId::new("lan:5"), DeviceId::new("lan:6")],
                },
                AreaSuggestion {
                    name: "Backyard".into(),
                    cameras: vec![DeviceId::new("lan:7"), DeviceId::new("lan:8")],
                },
            ]
        );
    }

    #[test]
    fn skips_already_assigned_cameras_and_existing_area_names() {
        let existing = vec![
            Area {
                id: "area:1".into(),
                name: "Garden".into(),
                cameras: vec![DeviceId::new("lan:1")],
            },
            Area {
                id: "area:2".into(),
                name: "Porch".into(),
                cameras: vec![],
            },
        ];
        let cams = vec![
            cam("lan:1", "Garden 1"),
            cam("lan:2", "Garden 2"),
            cam("lan:3", "Porch 1"),
            cam("lan:4", "Porch 2"),
            cam("lan:5", "Garage 1"),
            cam("lan:6", "Garage 2"),
        ];
        let out = suggest_areas(&cams, &existing);
        assert_eq!(
            out,
            vec![AreaSuggestion {
                name: "Garage".into(),
                cameras: vec![DeviceId::new("lan:5"), DeviceId::new("lan:6")],
            }]
        );
    }

    #[test]
    fn case_insensitive_grouping_prefers_capitalized_spelling() {
        let cams = vec![cam("lan:1", "garden 1"), cam("lan:2", "Garden 2")];
        let out = suggest_areas(&cams, &[]);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].name, "Garden");
        assert_eq!(
            out[0].cameras,
            vec![DeviceId::new("lan:1"), DeviceId::new("lan:2")]
        );
    }

    #[test]
    fn rejects_single_letter_or_numeric_only_prefixes() {
        let cams = vec![
            cam("lan:1", "101 Left"),
            cam("lan:2", "101 Right"),
            cam("lan:3", "A 1"),
            cam("lan:4", "A 2"),
            cam("lan:5", "OnlyOne"),
        ];
        assert!(suggest_areas(&cams, &[]).is_empty());
    }
}
