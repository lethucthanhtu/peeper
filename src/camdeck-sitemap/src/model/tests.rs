//! Tests for the site and learned files (synthetic data only).

use std::collections::BTreeMap;

use camdeck_geo::grid::{BlindSpot, PackedGrid};
use camdeck_geo::{Estimate, Method, Source};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::*;
use crate::key::{CameraKey, View, ViewKey};
use crate::pose::CameraPose;
use crate::transit::TransitStats;
use crate::zones::{Zone, ZoneId, ZoneKind};

pub(super) fn est(value: f32, source: Source) -> Estimate<f32> {
    Estimate {
        value,
        cov: 0.25,
        source,
    }
}

pub(super) fn pose_at(x: f32, y: f32, height: f32) -> CameraPose {
    CameraPose {
        xy: Estimate {
            value: [x, y],
            cov: [[1.0, 0.0], [0.0, 1.0]],
            source: Source::Auto(Method::SharedFeatures),
        },
        height_m: est(height, Source::Auto(Method::VanishingPoint)),
        yaw_deg: est(90.0, Source::Default),
        tilt_deg: est(30.0, Source::Default),
        hfov_deg: est(100.0, Source::Default),
        distortion: [0.0, 0.0],
        reach_set_m: None,
    }
}

pub(super) fn cam(name: &str) -> CameraKey {
    CameraKey(name.to_string())
}

pub(super) fn home(name: &str) -> ViewKey {
    ViewKey {
        camera: cam(name),
        view: View::Home,
    }
}

fn spot(id: u32, cx: f32, cy: f32) -> BlindSpot {
    BlindSpot {
        id,
        cells: vec![(0, 0)],
        centroid_m: [cx, cy],
        area_m2: 2.0,
    }
}

fn grid() -> PackedGrid {
    PackedGrid {
        origin: [-1, -2],
        w: 2,
        h: 2,
        kinds: vec![0, 1, 1, 2],
        cams: vec![0, 1, 3, 2],
    }
}

pub(super) fn site_with(cameras: &[(&str, f32, f32, f32)], spots: Vec<BlindSpot>) -> SiteFile {
    let cameras: BTreeMap<ViewKey, CameraPose> = cameras
        .iter()
        .map(|&(name, x, y, h)| (home(name), pose_at(x, y, h)))
        .collect();
    SiteFile::new(
        Origin { camera: cam("a") },
        cameras,
        grid(),
        spots,
        est(1.0, Source::Default),
        1_800_000_000,
    )
}

pub(super) fn site() -> SiteFile {
    site_with(
        &[("a", 0.0, 0.0, 3.0), ("b", 10.0, 0.0, 2.5)],
        vec![spot(1, 5.0, 5.0)],
    )
}

fn learned() -> LearnedFile {
    let mut file = LearnedFile::new();
    file.zones.insert(
        home("a"),
        vec![Zone {
            id: ZoneId(1),
            centre: [0.5, 0.5],
            radius: 0.1,
            kind: ZoneKind::Exit,
            count: 12,
        }],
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
    file
}

pub(super) fn with_json(bytes: &[u8], edit: impl FnOnce(&mut Value)) -> Vec<u8> {
    let mut value: Value = serde_json::from_slice(bytes).expect("valid json");
    edit(&mut value);
    serde_json::to_vec(&value).expect("serialise")
}

#[test]
fn roundtrip_v1() {
    assert_eq!(SITE_VERSION, 1);
    let mut original = site();
    original.set_edit(home("a"), OwnerEdit::CameraHeight(3.2));
    original.rename_blind_spot(1, Some("Behind the shed".to_string()));
    let opened = SiteFile::from_bytes(&original.to_bytes().expect("encodes")).expect("site opens");
    assert!(!opened.read_only);
    assert_eq!(opened.file, original);

    let original = learned();
    let opened =
        LearnedFile::from_bytes(&original.to_bytes().expect("encodes")).expect("learned opens");
    assert!(!opened.read_only);
    assert_eq!(opened.file, original);
}

#[test]
fn a_grid_that_is_too_big_or_does_not_add_up_is_not_opened() {
    let bytes = site().to_bytes().expect("encodes");
    for (field, value) in [("w", json!(4_000_000_000u32)), ("h", json!(9999))] {
        let bad = with_json(&bytes, |v| v["grid"][field] = value.clone());
        assert!(
            matches!(SiteFile::from_bytes(&bad), Err(FileError::Malformed(_))),
            "{field}"
        );
    }
    let short = with_json(&bytes, |v| v["grid"]["kinds"] = json!([0]));
    assert!(matches!(
        SiteFile::from_bytes(&short),
        Err(FileError::Malformed(_))
    ));
}

#[test]
fn unknown_fields_are_kept_on_roundtrip() {
    let bytes = with_json(&site().to_bytes().expect("encodes"), |v| {
        v["future_top"] = json!({"a": [1, 2]});
        v["blind_spots"][0]["future_spot"] = json!("x");
    });
    let opened = SiteFile::from_bytes(&bytes).expect("opens");
    assert!(!opened.read_only);
    let again: Value =
        serde_json::from_slice(&opened.file.to_bytes().expect("encodes")).expect("json");
    assert_eq!(again["future_top"], json!({"a": [1, 2]}));
    assert_eq!(again["blind_spots"][0]["future_spot"], json!("x"));

    let bytes = with_json(&learned().to_bytes().expect("encodes"), |v| {
        v["future"] = json!(7)
    });
    let opened = LearnedFile::from_bytes(&bytes).expect("opens");
    let again: Value =
        serde_json::from_slice(&opened.file.to_bytes().expect("encodes")).expect("json");
    assert_eq!(again["future"], json!(7));
}

#[test]
fn newer_version_opens_read_only() {
    let bytes = with_json(&site().to_bytes().expect("encodes"), |v| {
        v["version"] = json!(SITE_VERSION + 1);
        v["added_later"] = json!(true);
    });
    let opened = SiteFile::from_bytes(&bytes).expect("a newer file still opens");
    assert!(opened.read_only);
    assert_eq!(opened.file.version, SITE_VERSION + 1);
    let again: Value =
        serde_json::from_slice(&opened.file.to_bytes().expect("encodes")).expect("json");
    assert_eq!(again["version"], json!(SITE_VERSION + 1));
    assert_eq!(again["added_later"], json!(true));

    let bytes = with_json(&learned().to_bytes().expect("encodes"), |v| {
        v["version"] = json!(LEARNED_VERSION + 1);
    });
    assert!(LearnedFile::from_bytes(&bytes).expect("opens").read_only);
}

#[test]
fn newer_file_with_a_different_shape_is_refused_not_guessed() {
    let bytes = with_json(&site().to_bytes().expect("encodes"), |v| {
        v["version"] = json!(SITE_VERSION + 1);
        v["cameras"] = json!("not a list any more");
    });
    assert_eq!(
        SiteFile::from_bytes(&bytes).err(),
        Some(FileError::TooNew {
            found: SITE_VERSION + 1
        })
    );
}

#[test]
fn bad_files_are_errors() {
    assert!(matches!(
        SiteFile::from_bytes(b"not json"),
        Err(FileError::Malformed(_))
    ));
    assert_eq!(
        SiteFile::from_bytes(b"{}").err(),
        Some(FileError::MissingVersion)
    );
    let zero = with_json(&site().to_bytes().expect("encodes"), |v| {
        v["version"] = json!(0)
    });
    assert_eq!(
        SiteFile::from_bytes(&zero).err(),
        Some(FileError::UnsupportedVersion(0))
    );
    let broken = with_json(&site().to_bytes().expect("encodes"), |v| {
        v["grid"] = json!(3)
    });
    assert!(matches!(
        SiteFile::from_bytes(&broken),
        Err(FileError::Malformed(_))
    ));
}

#[test]
fn edits_anchored_to_viewkey_survive_rebuild() {
    let mut old = site();
    old.set_edit(home("a"), OwnerEdit::CameraHeight(3.0));
    // An edit for a view the next build does not see stays for later.
    old.set_edit(home("gone"), OwnerEdit::CameraYaw(10.0));

    let fresh = site_with(&[("a", 0.0, 0.0, 2.0), ("b", 10.0, 0.0, 2.5)], Vec::new());
    assert_eq!(fresh.cameras[&home("a")].height_m.value, 2.0);

    let rebuilt = old.rebuilt(fresh);
    let height = rebuilt.cameras[&home("a")].height_m;
    assert_eq!(height.value, 3.0);
    assert_eq!(height.source, Source::OwnerSet);
    assert_eq!(
        rebuilt.cameras[&home("b")].height_m.source,
        Source::Auto(Method::VanishingPoint)
    );
    assert_eq!(
        rebuilt.edits[&home("gone")],
        vec![OwnerEdit::CameraYaw(10.0)]
    );
}

#[test]
fn a_later_edit_of_the_same_kind_replaces_the_earlier_one() {
    let mut site = site();
    site.set_edit(home("a"), OwnerEdit::CameraHeight(3.0));
    site.set_edit(home("a"), OwnerEdit::CameraPosition([4.0, 5.0]));
    site.set_edit(home("a"), OwnerEdit::CameraHeight(3.5));
    assert_eq!(
        site.edits[&home("a")],
        vec![
            OwnerEdit::CameraPosition([4.0, 5.0]),
            OwnerEdit::CameraHeight(3.5)
        ]
    );
    let pose = &site.cameras[&home("a")];
    assert_eq!(pose.height_m.value, 3.5);
    assert_eq!(pose.xy.value, [4.0, 5.0]);
    assert_eq!(pose.xy.source, Source::OwnerSet);
}

#[test]
fn blind_spot_names_survive_a_rebuild() {
    let mut old = site_with(
        &[("a", 0.0, 0.0, 3.0)],
        vec![spot(1, 5.0, 5.0), spot(2, 20.0, 0.0)],
    );
    old.rename_blind_spot(2, Some("Bins".to_string()));
    assert!(!old.rename_blind_spot(99, Some("Nothing".to_string())));

    // The next build finds the spots in another order and a little moved, plus a new one.
    let fresh = site_with(
        &[("a", 0.0, 0.0, 3.0)],
        vec![spot(1, -30.0, 0.0), spot(2, 20.5, 0.4), spot(3, 5.2, 4.9)],
    );
    let rebuilt = old.rebuilt(fresh);
    let name_near = |x: f32| {
        rebuilt
            .blind_spots
            .iter()
            .find(|s| (s.spot.centroid_m[0] - x).abs() < 1.0)
            .map(|s| (s.key, s.name.clone()))
    };
    assert_eq!(name_near(20.5), Some((2, Some("Bins".to_string()))));
    assert_eq!(name_near(5.2), Some((1, None)));
    let (new_key, new_name) = name_near(-30.0).expect("the new spot is kept");
    assert!(new_key > 2, "a new spot gets a key nobody used before");
    assert_eq!(new_name, None);
}

#[test]
fn files_have_no_tracks_or_appearance() {
    fn keys(value: &Value, out: &mut Vec<String>) {
        match value {
            Value::Object(map) => {
                for (k, v) in map {
                    out.push(k.to_lowercase());
                    keys(v, out);
                }
            }
            Value::Array(items) => items.iter().for_each(|v| keys(v, out)),
            _ => {}
        }
    }
    let mut full = site();
    full.set_edit(home("a"), OwnerEdit::CameraHeight(3.0));
    for bytes in [
        full.to_bytes().expect("encodes"),
        learned().to_bytes().expect("encodes"),
    ] {
        let mut all = Vec::new();
        keys(&serde_json::from_slice(&bytes).expect("json"), &mut all);
        assert!(!all.is_empty());
        for banned in [
            "track",
            "hist",
            "appearance",
            "crossing",
            "timestamp",
            "person",
        ] {
            assert!(
                all.iter().all(|k| !k.contains(banned)),
                "a stored key mentions {banned}: {all:?}"
            );
        }
    }
}

#[test]
fn rekey_on_canonical_change() {
    let (old, new) = (cam("twin-old"), cam("twin-canonical"));
    let mut site = site_with(
        &[("twin-old", 1.0, 1.0, 3.0), ("b", 10.0, 0.0, 2.5)],
        vec![],
    );
    site.origin = Origin {
        camera: old.clone(),
    };
    site.set_edit(home("twin-old"), OwnerEdit::CameraHeight(3.0));
    site.rekey(&old, &new);
    assert!(site.cameras.contains_key(&home("twin-canonical")));
    assert!(!site.cameras.contains_key(&home("twin-old")));
    assert!(site.edits.contains_key(&home("twin-canonical")));
    assert!(!site.edits.contains_key(&home("twin-old")));
    assert_eq!(site.origin.camera, new);
    assert!(site.cameras.contains_key(&home("b")));

    let mut file = LearnedFile::new();
    file.zones.insert(home("twin-old"), Vec::new());
    file.heights.insert(home("twin-old"), HeightAgg::default());
    file.rekey(&old, &new);
    assert!(file.zones.contains_key(&home("twin-canonical")));
    assert!(file.heights.contains_key(&home("twin-canonical")));
    assert!(!file.zones.contains_key(&home("twin-old")));
}

#[test]
fn rekey_keeps_the_entry_that_already_has_the_new_key() {
    let (old, new) = (cam("old"), cam("new"));
    let mut site = site_with(&[("old", 1.0, 1.0, 3.0), ("new", 7.0, 7.0, 2.0)], vec![]);
    site.rekey(&old, &new);
    assert_eq!(site.cameras.len(), 1);
    assert_eq!(site.cameras[&home("new")].xy.value, [7.0, 7.0]);
}

/// The owner's field of view and reach of camera `name`, as the map holds them.
fn owner_view(site: &SiteFile, name: &str) -> (f32, Source, Option<f32>) {
    let pose = &site.cameras[&home(name)];
    (pose.hfov_deg.value, pose.hfov_deg.source, pose.reach_set_m)
}

/// Camera `name` with an owner-set field of view of 72 degrees and reach of 14 metres.
fn set_view(site: &mut SiteFile, name: &str) {
    site.set_edit(home(name), OwnerEdit::CameraHfov(72.0));
    site.set_edit(home(name), OwnerEdit::CameraReach(14.0));
}

const OWNER_VIEW: (f32, Source, Option<f32>) = (72.0, Source::OwnerSet, Some(14.0));

#[test]
fn the_owners_view_survives_the_file_and_a_rebuild() {
    let mut old = site();
    set_view(&mut old, "a");
    let opened = SiteFile::from_bytes(&old.to_bytes().expect("encodes")).expect("opens");
    assert!(!opened.read_only);
    assert_eq!(opened.file, old);
    assert_eq!(owner_view(&opened.file, "a"), OWNER_VIEW);

    let rebuilt = opened.file.rebuilt(site());
    assert_eq!(owner_view(&rebuilt, "a"), OWNER_VIEW);
    assert_eq!(owner_view(&rebuilt, "b"), (100.0, Source::Default, None));
}

#[test]
fn the_owners_view_follows_a_rekey_and_the_next_rebuild() {
    let cameras = [("new", 1.0, 1.0, 3.0), ("b", 10.0, 0.0, 2.5)];
    let mut site = site_with(&[("old", 1.0, 1.0, 3.0), cameras[1]], vec![]);
    set_view(&mut site, "old");
    site.rekey(&cam("old"), &cam("new"));
    assert_eq!(owner_view(&site, "new"), OWNER_VIEW);
    let rebuilt = site.rebuilt(site_with(&cameras, vec![]));
    assert_eq!(owner_view(&rebuilt, "new"), OWNER_VIEW);
}

#[test]
fn a_file_without_an_owner_view_reads_and_writes_as_before() {
    let bytes = site().to_bytes().expect("encodes");
    assert!(!String::from_utf8_lossy(&bytes).contains("reach_set_m"));
    let opened = SiteFile::from_bytes(&bytes).expect("opens").file;
    assert_eq!(owner_view(&opened, "a"), (100.0, Source::Default, None));
}

/// The owner's edits as builds up to 0.5.60 know them.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
enum OldEdit {
    #[serde(rename = "CameraHeight")]
    Height(f32),
    #[serde(rename = "CameraPosition")]
    Position([f32; 2]),
    #[serde(rename = "CameraYaw")]
    Yaw(f32),
}

/// The part of the site file that holds [`OldEdit`]s, at the version those builds write.
#[derive(Debug, Serialize, Deserialize)]
struct OldSite {
    #[serde(default, with = "file::pairs")]
    edits: BTreeMap<ViewKey, Vec<OldEdit>>,
}

impl file::Versioned for OldSite {
    const VERSION: u32 = 1;
}

/// An error here is what makes the app lock the map and leave the file alone, so an older build
/// never writes over an answer it cannot read. That is why the version did not change.
#[test]
fn an_older_build_does_not_open_a_file_with_an_owner_view() {
    let read = |edit: OwnerEdit| {
        let mut site = site();
        site.set_edit(home("a"), edit);
        file::decode::<OldSite>(&site.to_bytes().expect("encodes"))
    };
    let known = read(OwnerEdit::CameraHeight(3.0)).expect("an edit it knows");
    assert_eq!(known.file.edits[&home("a")], [OldEdit::Height(3.0)]);
    for edit in [OwnerEdit::CameraHfov(72.0), OwnerEdit::CameraReach(14.0)] {
        assert!(
            matches!(read(edit), Err(FileError::Malformed(_))),
            "{edit:?}"
        );
    }
}
