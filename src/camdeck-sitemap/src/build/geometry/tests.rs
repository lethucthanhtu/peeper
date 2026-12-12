//! Tests for merging estimator findings into the spatial section (synthetic data only).

use camdeck_geo::cues::{FoundKind, FoundStructure, HeightBound, Support};
use camdeck_geo::{Estimate, Source};
use serde_json::{Map, json};

use super::*;
use crate::model::{Mount, MountEstimate, PoseBasis, Side};

fn key(id: u32, name: &str) -> CameraKeyId {
    CameraKeyId {
        id,
        key: CameraKey(name.to_string()),
    }
}

fn found(kind: FoundKind, points: &[[f32; 2]], cameras: &[u32]) -> FoundStructure {
    FoundStructure {
        kind,
        points: points.to_vec(),
        height: HeightBound::default(),
        uncertainty_m: 0.4,
        confidence: 0.8,
        cameras: cameras.to_vec(),
        support: Support::default(),
    }
}

fn findings(structures: Vec<FoundStructure>) -> Findings {
    Findings {
        structures,
        ..Findings::default()
    }
}

fn structure(id: u32, source: Provenance) -> Structure {
    Structure {
        id,
        kind: StructureKind::Wall,
        points: vec![[0.0, 0.0], [1.0, 0.0]],
        height: HeightRange::default(),
        source,
        confidence: 1.0,
        uncertainty_m: 0.1,
        replaces: None,
        seen_by: Vec::new(),
        extra: Map::new(),
    }
}

fn with_structures(structures: Vec<Structure>) -> Spatial {
    Spatial {
        structures,
        ..Spatial::default()
    }
}

const WALL: [[f32; 2]; 2] = [[0.0, 4.0], [6.0, 4.0]];

#[test]
fn a_found_wall_becomes_a_detected_structure() {
    let out = merge_findings(
        None,
        &findings(vec![found(FoundKind::Wall, &WALL, &[])]),
        &[],
    );
    assert_eq!(out.structures.len(), 1);
    let s = &out.structures[0];
    assert_eq!(s.id, 1);
    assert_eq!(s.kind, StructureKind::Wall);
    assert_eq!(s.points, WALL.to_vec());
    assert_eq!(s.source, Provenance::Detected);
    assert_eq!((s.confidence, s.uncertainty_m), (0.8, 0.4));
    assert_eq!(s.replaces, None);
}

#[test]
fn a_found_building_keeps_its_kind_and_ring() {
    let ring = [[0.0, 0.0], [4.0, 0.0], [4.0, 3.0], [0.0, 3.0]];
    let out = merge_findings(
        None,
        &findings(vec![found(FoundKind::Building, &ring, &[])]),
        &[],
    );
    assert_eq!(out.structures[0].kind, StructureKind::Building);
    assert_eq!(out.structures[0].points, ring.to_vec());
}

#[test]
fn an_unknown_height_stays_unknown() {
    let out = merge_findings(
        None,
        &findings(vec![found(FoundKind::Wall, &WALL, &[])]),
        &[],
    );
    assert_eq!(out.structures[0].height, HeightRange::default());
}

#[test]
fn a_height_range_is_copied_end_by_end() {
    let mut tall = found(FoundKind::Wall, &WALL, &[]);
    tall.height = HeightBound {
        min_m: Some(1.8),
        max_m: Some(2.4),
        estimate: None,
    };
    let mut lower_only = found(FoundKind::Wall, &WALL, &[]);
    lower_only.height.min_m = Some(1.0);
    let out = merge_findings(None, &findings(vec![tall, lower_only]), &[]);
    assert_eq!(
        out.structures[0].height,
        HeightRange {
            min_m: Some(1.8),
            max_m: Some(2.4)
        }
    );
    assert_eq!(
        out.structures[1].height,
        HeightRange {
            min_m: Some(1.0),
            max_m: None
        }
    );
}

#[test]
fn seen_by_follows_the_camera_mapping_and_skips_unmapped_ids() {
    let keys = [key(1, "front"), key(2, "garden")];
    let out = merge_findings(
        None,
        &findings(vec![found(FoundKind::Wall, &WALL, &[2, 9, 1])]),
        &keys,
    );
    assert_eq!(
        out.structures[0].seen_by,
        vec![CameraKey("front".into()), CameraKey("garden".into())]
    );
}

#[test]
fn old_detections_are_replaced() {
    let before = with_structures(vec![structure(1, Provenance::Detected)]);
    let out = merge_findings(
        Some(before),
        &findings(vec![found(FoundKind::Wall, &WALL, &[])]),
        &[],
    );
    assert_eq!(out.structures.len(), 1);
    assert_eq!(out.structures[0].points, WALL.to_vec());
}

#[test]
fn a_rebuild_with_nothing_found_drops_the_old_detections() {
    let before = with_structures(vec![structure(1, Provenance::Detected)]);
    let out = merge_findings(Some(before), &Findings::default(), &[]);
    assert!(out.structures.is_empty());
}

#[test]
fn owner_structures_survive_untouched() {
    let mut owner = structure(5, Provenance::Owner);
    owner.replaces = Some(2);
    owner.points = vec![[9.0, 9.0], [9.0, 12.0]];
    let before = with_structures(vec![structure(2, Provenance::Detected), owner.clone()]);
    let out = merge_findings(
        Some(before),
        &findings(vec![found(FoundKind::Wall, &WALL, &[])]),
        &[],
    );
    assert_eq!(out.structures.len(), 2);
    assert_eq!(out.structures[0], owner);
    assert_eq!(out.structures[1].source, Provenance::Detected);
}

#[test]
fn fresh_keys_avoid_dropped_and_referenced_keys() {
    let mut owner = structure(3, Provenance::Owner);
    owner.replaces = Some(7);
    let mut before = with_structures(vec![structure(4, Provenance::Detected), owner]);
    before.mount_facts.insert(
        CameraKey("front".into()),
        Mount::OnWall {
            structure: 11,
            side: Side::Left,
        },
    );
    let out = merge_findings(
        Some(before),
        &findings(vec![
            found(FoundKind::Wall, &WALL, &[]),
            found(FoundKind::Wall, &[[0.0, 0.0], [0.0, 2.0]], &[]),
        ]),
        &[],
    );
    let ids: Vec<u32> = out.structures.iter().map(|s| s.id).collect();
    assert_eq!(ids, vec![3, 12, 13]);
}

#[test]
fn mounts_ground_and_extra_are_untouched() {
    let mut before = with_structures(vec![structure(1, Provenance::Detected)]);
    before.mounts.insert(
        CameraKey("front".into()),
        MountEstimate {
            height_m: Estimate {
                value: 2.8,
                cov: 0.25,
                source: Source::Default,
            },
            tilt_deg: Estimate {
                value: 25.0,
                cov: 0.25,
                source: Source::Default,
            },
            mount: Mount::Outdoor,
            confidence: 0.5,
            basis: PoseBasis {
                xy: [0.0, 0.0],
                yaw_deg: 90.0,
            },
            extra: Map::new(),
        },
    );
    before
        .mount_facts
        .insert(CameraKey("garden".into()), Mount::Indoor);
    before.extra.insert("future".into(), json!({"a": 1}));
    let expected = before.clone();
    let out = merge_findings(
        Some(before),
        &findings(vec![found(FoundKind::Wall, &WALL, &[])]),
        &[],
    );
    assert_eq!(out.mounts, expected.mounts);
    assert_eq!(out.mount_facts, expected.mount_facts);
    assert_eq!(out.ground, expected.ground);
    assert_eq!(out.extra, expected.extra);
}

#[test]
fn site_cues_read_the_documented_json() {
    let cues: SiteCues = serde_json::from_value(json!({
        "keys": [{"id": 1, "key": "front"}],
        "cameras": [{"id": 1, "xy": [0.0, 0.0], "xy_sigma_m": 0.1}],
        "corners": [{"camera": 1, "at": [6.0, 4.0], "sigma_m": 0.2}],
        "ground_edges": [{"camera": 1, "ends": [[0.0, 4.0], [6.0, 4.0]], "sigma_m": 0.2}],
    }))
    .expect("cues");
    assert_eq!(cues.set.cameras.len(), 1);
    assert_eq!(cues.set.corners.len(), 1);
    assert_eq!(cues.set.ground_edges.len(), 1);
    assert!(cues.set.cutoffs.is_empty());
    assert_eq!(cues.camera(1), Some(&CameraKey("front".into())));
    assert_eq!(cues.camera(2), None);
}

#[test]
fn site_cues_without_keys_still_read() {
    let cues: SiteCues = serde_json::from_value(json!({})).expect("empty");
    assert!(cues.keys.is_empty());
    assert_eq!(cues.set, CueSet::default());
}

#[test]
fn site_cues_round_trip() {
    let cues: SiteCues = serde_json::from_value(json!({
        "keys": [{"id": 4, "key": "gate"}],
        "corners": [{"camera": 4, "at": [1.0, 2.0], "sigma_m": 0.5}],
    }))
    .expect("cues");
    let again: SiteCues =
        serde_json::from_value(serde_json::to_value(&cues).expect("to")).expect("from");
    assert_eq!(again, cues);
}
