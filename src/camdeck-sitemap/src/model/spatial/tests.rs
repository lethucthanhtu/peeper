//! Tests for the spatial section of the site file (synthetic data only).

use camdeck_geo::Source;
use serde_json::{Value, json};

use super::*;
use crate::model::tests::{cam, est, home, site, site_with, with_json};
use crate::model::{OwnerEdit, SITE_VERSION, SiteFile};

pub(super) fn structure(id: u32, kind: StructureKind, points: &[[f32; 2]]) -> Structure {
    Structure {
        id,
        kind,
        points: points.to_vec(),
        height: HeightRange {
            min_m: Some(2.0),
            max_m: None,
        },
        source: Provenance::Detected,
        confidence: 0.6,
        uncertainty_m: 0.3,
        replaces: None,
        seen_by: Vec::new(),
        extra: Map::new(),
    }
}

fn seen_by(mut s: Structure, cameras: &[&str]) -> Structure {
    s.seen_by = cameras.iter().map(|c| cam(c)).collect();
    s
}

pub(super) fn estimate(mount: Mount, xy: [f32; 2]) -> MountEstimate {
    MountEstimate {
        height_m: est(2.8, Source::Default),
        tilt_deg: est(25.0, Source::Default),
        mount,
        confidence: 0.5,
        basis: PoseBasis { xy, yaw_deg: 90.0 },
        extra: Map::new(),
    }
}

/// A house west of camera `a` and a fence south of the cameras, as one build found them.
fn detected() -> Spatial {
    let house = [[-8.0, -3.0], [-2.0, -3.0], [-2.0, 3.0], [-8.0, 3.0]];
    let fence = [[-10.0, -6.0], [20.0, -6.0]];
    Spatial {
        structures: vec![
            seen_by(structure(1, StructureKind::Building, &house), &["a"]),
            seen_by(structure(2, StructureKind::Wall, &fence), &["a", "b"]),
        ],
        ground: vec![GroundSample {
            xy: [5.0, 2.0],
            z_m: -0.4,
            uncertainty_m: 0.2,
            source: Provenance::Detected,
            seen_by: vec![cam("b")],
            extra: Map::new(),
        }],
        mounts: [
            (cam("a"), estimate(Mount::Outdoor, [0.0, 0.0])),
            (cam("b"), estimate(Mount::Outdoor, [10.0, 0.0])),
        ]
        .into(),
        mount_facts: BTreeMap::new(),
        extra: Map::new(),
    }
}

fn with_spatial(spatial: Spatial) -> SiteFile {
    let mut file = site();
    file.spatial = Some(spatial);
    file
}

fn reopen(file: &SiteFile) -> SiteFile {
    let bytes = file.to_bytes().expect("encodes");
    SiteFile::from_bytes(&bytes).expect("opens").file
}

fn owner_house() -> Structure {
    let mut s = structure(
        0,
        StructureKind::Building,
        &[[-9.0, -4.0], [-1.0, -4.0], [-1.0, 4.0], [-9.0, 4.0]],
    );
    s.replaces = Some(1);
    s
}

#[test]
fn legacy_site_file_opens_without_spatial_section() {
    let legacy = site().to_bytes().expect("encodes");
    let value: Value = serde_json::from_slice(&legacy).expect("json");
    assert!(
        value.get("spatial").is_none(),
        "a 2D map writes no spatial key"
    );

    let opened = SiteFile::from_bytes(&legacy).expect("opens");
    assert!(!opened.read_only);
    assert_eq!(opened.file.spatial, None);
    assert_eq!(opened.file.to_bytes().expect("encodes"), legacy);
    assert_eq!(opened.file.outside_cameras(), Vec::<CameraKey>::new());
}

#[test]
fn spatial_section_roundtrips() {
    let mut spatial = detected();
    spatial.add_owner_structure(owner_house());
    spatial.set_mount_fact(
        cam("b"),
        Mount::OnWall {
            structure: 2,
            side: Side::Left,
        },
    );
    let original = with_spatial(spatial);
    assert_eq!(reopen(&original), original);

    let value: Value =
        serde_json::from_slice(&original.to_bytes().expect("encodes")).expect("json");
    let spatial = &value["spatial"];
    assert_eq!(spatial["structures"][0]["kind"], json!("building"));
    assert_eq!(spatial["structures"][0]["source"], json!("detected"));
    assert_eq!(spatial["structures"][0]["height"], json!({ "min_m": 2.0 }));
    assert_eq!(spatial["structures"][2]["source"], json!("owner"));
    assert_eq!(spatial["structures"][2]["replaces"], json!(1));
    assert_eq!(spatial["mounts"]["a"]["mount"], json!("outdoor"));
    assert_eq!(
        spatial["mount_facts"]["b"],
        json!({ "on_wall": { "structure": 2, "side": "left" } })
    );
}

#[test]
fn unknown_spatial_fields_survive() {
    let bytes = with_spatial(detected()).to_bytes().expect("encodes");
    let bytes = with_json(&bytes, |v| {
        let spatial = &mut v["spatial"];
        spatial["roofs"] = json!([{ "pitch": 30 }]);
        spatial["structures"][0]["material"] = json!("brick");
        spatial["ground"][0]["surface"] = json!("grass");
        spatial["mounts"]["a"]["bracket"] = json!("pole");
    });
    let opened = SiteFile::from_bytes(&bytes).expect("opens");
    assert!(!opened.read_only);
    let again: Value =
        serde_json::from_slice(&opened.file.to_bytes().expect("encodes")).expect("json");
    let spatial = &again["spatial"];
    assert_eq!(spatial["roofs"], json!([{ "pitch": 30 }]));
    assert_eq!(spatial["structures"][0]["material"], json!("brick"));
    assert_eq!(spatial["ground"][0]["surface"], json!("grass"));
    assert_eq!(spatial["mounts"]["a"]["bracket"], json!("pole"));

    // A rebuild keeps them too.
    let rebuilt = opened.file.rebuilt(with_spatial(detected()));
    let spatial = rebuilt.spatial.expect("section kept");
    assert_eq!(spatial.extra.get("roofs"), Some(&json!([{ "pitch": 30 }])));
}

#[test]
fn owner_fact_overrides_matching_estimate_only() {
    let mut spatial = detected();
    let id = spatial.add_owner_structure(owner_house());
    assert_eq!(id, 3, "a key no structure used");
    let shown: Vec<u32> = spatial.structures_in_effect().map(|s| s.id).collect();
    assert_eq!(
        shown,
        vec![2, 3],
        "the corrected house is hidden, the fence stays"
    );
    assert!(
        spatial.structures.iter().any(|s| s.id == 1),
        "the detection stays as evidence"
    );

    spatial.set_mount_fact(cam("a"), Mount::Indoor);
    assert_eq!(spatial.mount_of(&cam("a")), Mount::Indoor);
    assert_eq!(spatial.mount_of(&cam("b")), Mount::Outdoor);
    assert_eq!(spatial.mount_of(&cam("c")), Mount::Unknown);
    assert_eq!(
        spatial.mounts[&cam("a")].mount,
        Mount::Outdoor,
        "the estimate stays"
    );
}

#[test]
fn owner_geometry_survives_rebuild() {
    let mut spatial = detected();
    let owner = spatial.add_owner_structure(owner_house());
    spatial.set_mount_fact(cam("a"), Mount::Indoor);
    spatial.ground.push(GroundSample {
        xy: [0.0, 8.0],
        z_m: 1.0,
        uncertainty_m: 0.0,
        source: Provenance::Owner,
        seen_by: Vec::new(),
        extra: Map::new(),
    });
    let mut old = with_spatial(spatial);
    old.set_edit(home("a"), OwnerEdit::CameraHeight(3.2));

    // The next build finds the house 0.4 m off under its own numbering, plus a shed.
    let mut fresh = detected();
    for s in &mut fresh.structures {
        s.id += 40;
        for p in &mut s.points {
            p[0] += 0.4;
        }
    }
    fresh.structures.push(seen_by(
        structure(
            7,
            StructureKind::Building,
            &[[12.0, 4.0], [14.0, 4.0], [14.0, 6.0]],
        ),
        &["b"],
    ));
    let rebuilt = old.rebuilt(with_spatial(fresh));
    let spatial = rebuilt.spatial.as_ref().expect("section kept");

    let ids: Vec<(u32, Provenance)> = spatial
        .structures
        .iter()
        .map(|s| (s.id, s.source))
        .collect();
    assert!(
        ids.contains(&(1, Provenance::Detected)),
        "the house keeps its key: {ids:?}"
    );
    assert!(
        ids.contains(&(2, Provenance::Detected)),
        "the fence keeps its key: {ids:?}"
    );
    assert!(ids.contains(&(owner, Provenance::Owner)));
    assert!(
        ids.iter().all(|&(id, _)| id != 41 && id != 42),
        "no build numbering leaks: {ids:?}"
    );
    let shed = spatial
        .structures
        .iter()
        .find(|s| s.points[0] == [12.0, 4.0])
        .expect("shed");
    assert!(shed.id > owner, "a new detection takes an unused key");

    let shown: Vec<u32> = spatial.structures_in_effect().map(|s| s.id).collect();
    assert!(
        !shown.contains(&1),
        "the owner's correction still hides the house"
    );
    assert_eq!(spatial.mount_of(&cam("a")), Mount::Indoor);
    assert!(spatial.ground.iter().any(|g| g.source == Provenance::Owner));
    assert_eq!(
        spatial
            .ground
            .iter()
            .filter(|g| g.source == Provenance::Detected)
            .count(),
        1
    );
    assert_eq!(rebuilt.cameras[&home("a")].height_m.value, 3.2);
}

#[test]
fn stale_camera_geometry_invalidates() {
    let mut spatial = detected();
    spatial.set_mount_fact(cam("b"), Mount::Outdoor);
    let old = with_spatial(spatial);

    // Camera b moved 3 m; the build found nothing new.
    let fresh = site_with(&[("a", 0.0, 0.0, 3.0), ("b", 10.0, 3.0, 2.5)], Vec::new());
    let rebuilt = old.rebuilt(fresh);
    let spatial = rebuilt.spatial.as_ref().expect("section kept");
    let ids: Vec<u32> = spatial.structures.iter().map(|s| s.id).collect();
    assert_eq!(ids, vec![1], "only what camera a alone saw is kept");
    assert!(spatial.ground.is_empty(), "b's ground sample is stale");
    assert!(spatial.mounts.contains_key(&cam("a")));
    assert!(
        !spatial.mounts.contains_key(&cam("b")),
        "b's estimate is stale"
    );
    assert_eq!(
        spatial.mount_of(&cam("b")),
        Mount::Outdoor,
        "the owner's fact is not"
    );

    // A camera that is gone from the map makes its detections stale too.
    let fresh = site_with(&[("b", 10.0, 0.0, 2.5)], Vec::new());
    let rebuilt = old.rebuilt(fresh);
    let spatial = rebuilt.spatial.as_ref().expect("section kept");
    assert!(spatial.structures.is_empty());
    assert!(!spatial.mounts.contains_key(&cam("a")));

    // Turning past the limit counts as moving.
    let mut fresh = site();
    if let Some(pose) = fresh.cameras.get_mut(&home("a")) {
        pose.yaw_deg.value += 30.0;
    }
    let rebuilt = old.rebuilt(fresh);
    let spatial = rebuilt.spatial.as_ref().expect("section kept");
    assert!(!spatial.mounts.contains_key(&cam("a")));
    assert!(spatial.mounts.contains_key(&cam("b")));
}

#[test]
fn newer_file_read_only() {
    let bytes = with_spatial(detected()).to_bytes().expect("encodes");
    let bytes = with_json(&bytes, |v| {
        v["version"] = json!(SITE_VERSION + 1);
        v["spatial"]["terrain_mesh"] = json!("v2");
    });
    let opened = SiteFile::from_bytes(&bytes).expect("opens");
    assert!(opened.read_only);
    let spatial = opened.file.spatial.as_ref().expect("section read");
    assert_eq!(spatial.structures.len(), 2);
    assert_eq!(spatial.extra.get("terrain_mesh"), Some(&json!("v2")));
}

#[test]
fn rekey_moves_mounts_and_evidence() {
    let mut spatial = detected();
    spatial.set_mount_fact(cam("a"), Mount::Indoor);
    let mut file = with_spatial(spatial);
    file.rekey(&cam("a"), &cam("a2"));
    let spatial = file.spatial.as_ref().expect("section kept");
    assert_eq!(spatial.mount_of(&cam("a2")), Mount::Indoor);
    assert!(spatial.mounts.contains_key(&cam("a2")));
    assert!(!spatial.mounts.contains_key(&cam("a")));
    assert_eq!(spatial.structures[1].seen_by, vec![cam("a2"), cam("b")]);
}

#[test]
fn a_fresh_wall_mount_follows_its_structure_to_the_carried_key() {
    let old = with_spatial(detected());
    let mut fresh = detected();
    for s in &mut fresh.structures {
        s.id += 40;
    }
    let on_fence = Mount::OnWall {
        structure: 42,
        side: Side::Left,
    };
    fresh
        .mounts
        .insert(cam("a"), estimate(on_fence, [0.0, 0.0]));
    let rebuilt = old.rebuilt(with_spatial(fresh));
    let spatial = rebuilt.spatial.as_ref().expect("section kept");
    assert_eq!(spatial.mount_of(&cam("a")).structure(), Some(2));
}

#[test]
fn a_dropped_key_is_not_reused_while_something_points_at_it() {
    let mut spatial = detected();
    spatial.set_mount_fact(
        cam("b"),
        Mount::OnWall {
            structure: 2,
            side: Side::Right,
        },
    );
    let mut correction = owner_house();
    correction.replaces = Some(9);
    spatial.add_owner_structure(correction);
    spatial.structures.retain(|s| s.id != 2);
    let id = spatial.add_owner_structure(owner_house());
    assert!(id > 9, "keys 2 and 9 are still referred to: got {id}");
}

#[test]
fn turning_across_180_degrees_is_measured_the_short_way() {
    let mut old = site();
    let mut spatial = detected();
    for estimate in spatial.mounts.values_mut() {
        estimate.basis.yaw_deg = 175.0;
    }
    if let Some(pose) = old.cameras.get_mut(&home("a")) {
        pose.yaw_deg.value = 175.0;
    }
    old.spatial = Some(spatial);
    let mut fresh = site();
    if let Some(pose) = fresh.cameras.get_mut(&home("a")) {
        pose.yaw_deg.value = -175.0;
    }
    let rebuilt = old.rebuilt(fresh);
    let spatial = rebuilt.spatial.as_ref().expect("section kept");
    assert!(
        spatial.mounts.contains_key(&cam("a")),
        "10 degrees is not past the limit"
    );
    assert_eq!(spatial.structures.len(), 2);
}

#[test]
fn an_unknown_owner_mount_clears_the_fact_and_keeps_the_estimate() {
    let mut spatial = detected();
    spatial.set_mount_fact(cam("a"), Mount::Indoor);
    spatial.set_mount_fact(cam("a"), Mount::Unknown);
    assert!(!spatial.mount_facts.contains_key(&cam("a")));
    assert_eq!(spatial.mount_of(&cam("a")), Mount::Outdoor);
}
