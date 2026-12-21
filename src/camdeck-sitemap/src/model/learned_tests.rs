//! Tests for schema v2 of `learned.json`: sinks, the v1 upgrade and the allowed-keys rule.

use serde_json::{Value, json};

use super::tests::{home, with_json};
use super::*;
use crate::key::{CameraKey, View, ViewKey};
use crate::transit::TransitStats;
use crate::zones::{Zone, ZoneId, ZoneKind};

fn sinks() -> SinkCounts {
    SinkCounts {
        exits: 30,
        left_site: 12,
        indoors: 5,
        still: 2,
        blind: 1,
    }
}

/// A file with every part filled in, including a PTZ preset view.
fn populated() -> LearnedFile {
    let mut file = LearnedFile::new();
    let zone = |id: u32| Zone {
        id: ZoneId(id),
        centre: [0.5, 0.5],
        radius: 0.1,
        kind: ZoneKind::Both,
        count: 12,
    };
    file.zones.insert(home("a"), vec![zone(1)]);
    file.zones.insert(
        ViewKey {
            camera: CameraKey("b".to_string()),
            view: View::Preset(3),
        },
        vec![zone(2)],
    );
    file.transits.push(TransitStats {
        a: ZoneId(1),
        b: ZoneId(2),
        bins: vec![0, 3, 5],
        count: 8,
    });
    file.heights.insert(
        home("a"),
        HeightAgg {
            n: 4,
            sum_m: 6.8,
            sum_sq_m2: 11.6,
        },
    );
    file.sinks.insert(ZoneId(1), sinks());
    file
}

#[test]
fn version_is_2() {
    assert_eq!(LEARNED_VERSION, 2);
    assert_eq!(LearnedFile::new().version, 2);
}

#[test]
fn round_trip_keeps_sinks() {
    let original = populated();
    let opened = LearnedFile::from_bytes(&original.to_bytes().expect("encodes")).expect("opens");
    assert!(!opened.read_only);
    assert_eq!(opened.file, original);
    assert_eq!(opened.file.sinks[&ZoneId(1)], sinks());
}

#[test]
fn a_v1_file_reads_as_v2_with_empty_sinks() {
    let bytes = with_json(&populated().to_bytes().expect("encodes"), |v| {
        v["version"] = json!(1);
        v.as_object_mut().expect("object").remove("sinks");
    });
    let opened = LearnedFile::from_bytes(&bytes).expect("a v1 file opens");
    assert!(!opened.read_only);
    assert_eq!(opened.file.version, LEARNED_VERSION);
    assert!(opened.file.sinks.is_empty());
    assert_eq!(opened.file.zones.len(), 2);
    assert_eq!(opened.file.transits.len(), 1);
}

#[test]
fn a_newer_file_opens_read_only_and_keeps_what_it_added() {
    let bytes = with_json(&populated().to_bytes().expect("encodes"), |v| {
        v["version"] = json!(LEARNED_VERSION + 1);
        v["cells"] = json!([[[0, 0], 4]]);
    });
    let opened = LearnedFile::from_bytes(&bytes).expect("opens");
    assert!(opened.read_only);
    assert_eq!(opened.file.version, LEARNED_VERSION + 1);
    assert_eq!(opened.file.sinks[&ZoneId(1)], sinks());
    let again: Value =
        serde_json::from_slice(&opened.file.to_bytes().expect("encodes")).expect("json");
    assert_eq!(again["cells"], json!([[[0, 0], 4]]));
}

/// Every JSON object key a v2 file may contain. An id of a zone is allowed; ids of people or
/// tracks are not.
const ALLOWED: &[&str] = &[
    "version",
    "zones",
    "transits",
    "heights",
    "sinks",
    // view key
    "camera",
    "view",
    "Preset",
    // zone
    "id",
    "centre",
    "radius",
    "kind",
    "count",
    // transit stats
    "a",
    "b",
    "bins",
    // height sums
    "n",
    "sum_m",
    "sum_sq_m2",
    // sink counts
    "exits",
    "left_site",
    "indoors",
    "still",
    "blind",
];

/// Words that mean something per person or per moment; no key may contain one.
const FORBIDDEN: &[&str] = &[
    "track",
    "person",
    "story",
    "time",
    "stamp",
    "hour",
    "seen",
    "opened",
    "hist",
    "appearance",
    "picture",
];

fn collect_keys(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            for (key, inner) in map {
                out.push(key.clone());
                collect_keys(inner, out);
            }
        }
        Value::Array(items) => items.iter().for_each(|i| collect_keys(i, out)),
        _ => {}
    }
}

/// The keys of `value` (recursively) that are not allowed or look per person or per moment.
fn violations(value: &Value) -> Vec<String> {
    let mut keys = Vec::new();
    collect_keys(value, &mut keys);
    keys.into_iter()
        .filter(|k| {
            let low = k.to_lowercase();
            !ALLOWED.contains(&k.as_str())
                || FORBIDDEN.iter().any(|f| low.contains(f))
                || low.split('_').any(|part| part == "at")
        })
        .collect()
}

#[test]
fn schema_has_only_allowed_aggregate_keys() {
    let value: Value =
        serde_json::from_slice(&populated().to_bytes().expect("encodes")).expect("json");
    assert_eq!(violations(&value), Vec::<String>::new());
    let mut keys = Vec::new();
    collect_keys(&value, &mut keys);
    for wanted in ["sinks", "exits", "left_site", "indoors", "still", "blind"] {
        assert!(keys.iter().any(|k| k == wanted), "{wanted} not written");
    }
}

#[test]
fn schema_check_flags_ids_and_timestamps() {
    let mut value: Value =
        serde_json::from_slice(&populated().to_bytes().expect("encodes")).expect("json");
    value["sinks"][0][1]["track_id"] = json!(7);
    value["transits"][0]["timestamp"] = json!(1_700_000_000);
    value["zones"][0][1][0]["at"] = json!(5);
    value["heights"][0][1]["person"] = json!("x");
    let bad = violations(&value);
    for key in ["track_id", "timestamp", "at", "person"] {
        assert!(bad.iter().any(|k| k == key), "{key} not flagged: {bad:?}");
    }
}
