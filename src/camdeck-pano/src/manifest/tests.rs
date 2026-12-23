use super::*;

fn sample() -> ScanManifest {
    ScanManifest {
        version: MANIFEST_VERSION,
        id: "20261205-101500-K3QZ".into(),
        device_id: "cam-1".into(),
        created: "2026-12-05T10:15:00Z".into(),
        mode: ScanMode::Relative,
        outcome: Outcome::Done,
        abort_reason: None,
        hfov_prior_deg: 90.0,
        home_preset: Some(1),
        exclusions: Exclusions {
            sectors_deg: vec![],
            pano_rects_deg: vec![AngleRect {
                yaw_min: 10.0,
                yaw_max: 20.0,
                pitch_min: -5.0,
                pitch_max: 5.0,
            }],
            skipped_steps: vec![4],
        },
        frames: vec![
            FrameRecord {
                index: 0,
                file: "frames/00.jpg".into(),
                anchor: Anchor::Preset(1),
                captured: "2026-12-05T10:15:01Z".into(),
                settle_ms: 2140,
                unstable: false,
                masks: vec![MaskBox {
                    x: 0.1,
                    y: 0.2,
                    w: 0.05,
                    h: 0.2,
                    class: MaskClass::Person,
                }],
                pulse: None,
                measured_shift: None,
            },
            FrameRecord {
                index: 1,
                file: "frames/01.jpg".into(),
                anchor: Anchor::Pulses {
                    from: Box::new(Anchor::Preset(1)),
                    list: vec![Pulse {
                        pan: 0.5,
                        tilt: 0.0,
                        millis: 400,
                    }],
                },
                captured: "2026-12-05T10:15:05Z".into(),
                settle_ms: 1800,
                unstable: true,
                masks: vec![],
                pulse: Some(Pulse {
                    pan: 0.5,
                    tilt: 0.0,
                    millis: 400,
                }),
                measured_shift: Some(ShiftPx {
                    dx: 210.5,
                    dy: -1.0,
                }),
            },
        ],
        stitch: Some(StitchResult {
            status: StitchStatus::Ok,
            focal_px: 812.4,
            hfov_deg: Some(41.5),
            width: 6144,
            height: 1536,
            yaw_range_deg: [-150.0, 150.0],
            pitch_range_deg: [-30.0, 30.0],
            poses: vec![FramePose {
                index: 0,
                yaw: 0.0,
                pitch: 0.0,
                roll: 0.0,
                confidence: 0.9,
            }],
            unregistered: vec![],
        }),
        parked: Some(false),
        origin: Some(StartOrigin::Map),
    }
}

#[test]
fn serde_round_trip_keeps_everything() {
    let m = sample();
    let back = ScanManifest::from_json(&m.to_json().expect("json")).expect("parse");
    assert_eq!(back, m);
}

#[test]
fn anchors_use_the_documented_shapes() {
    let json = serde_json::to_value(sample()).expect("value");
    assert_eq!(json["mode"], "relative");
    assert_eq!(
        json["frames"][0]["anchor"],
        serde_json::json!({ "preset": 1 })
    );
    assert_eq!(json["frames"][0]["masks"][0]["class"], "person");
    assert_eq!(json["stitch"]["status"], "ok");
}

#[test]
fn other_versions_are_refused_before_the_rest_is_read() {
    let mut value = serde_json::to_value(sample()).expect("value");
    value["version"] = 2.into();
    // A future shape: frames is no longer a list. The version check still wins.
    value["frames"] = "something new".into();
    let err = ScanManifest::from_json(&value.to_string()).expect_err("version 2");
    assert!(matches!(
        err,
        ManifestError::UnsupportedVersion { found: 2 }
    ));
    assert!(matches!(
        ScanManifest::from_json("{}"),
        Err(ManifestError::Invalid(_))
    ));
}

#[test]
fn unknown_fields_and_missing_optionals_are_tolerated() {
    let mut value = serde_json::to_value(sample()).expect("value");
    value["added_in_a_later_version"] = true.into();
    value["frames"][0]["extra"] = 7.into();
    value.as_object_mut().expect("object").remove("stitch");
    value.as_object_mut().expect("object").remove("exclusions");
    value["frames"][0]
        .as_object_mut()
        .expect("object")
        .remove("masks");
    let m = ScanManifest::from_json(&value.to_string()).expect("parse");
    assert!(m.stitch.is_none() && m.exclusions == Exclusions::default());
    assert!(m.frames[0].masks.is_empty());
}

#[test]
fn angle_rect_wraps_yaw() {
    let r = AngleRect {
        yaw_min: 170.0,
        yaw_max: 190.0,
        pitch_min: -10.0,
        pitch_max: 10.0,
    };
    assert!(r.contains(-175.0, 0.0) && r.contains(180.0, 0.0));
    assert!(!r.contains(0.0, 0.0) && !r.contains(180.0, 20.0));
}

#[test]
fn stitch_result_exposes_its_equirect() {
    let e = sample().stitch.expect("stitch").equirect();
    assert_eq!((e.width, e.height), (6144, 1536));
    assert!((e.deg_per_px_x() - 300.0 / 6144.0).abs() < 1e-12);
}

#[test]
fn origin_and_frame_hfov_are_written_with_their_documented_names() {
    let json = serde_json::to_value(sample()).expect("value");
    assert_eq!(json["origin"], "map");
    assert_eq!(json["stitch"]["hfov_deg"], 41.5);
    let dialog = serde_json::to_value(StartOrigin::Dialog).expect("value");
    assert_eq!(dialog, "dialog");
}

#[test]
fn a_manifest_without_origin_and_hfov_loads_and_does_not_gain_them() {
    let mut value = serde_json::to_value(sample()).expect("value");
    value.as_object_mut().expect("object").remove("origin");
    value["stitch"]
        .as_object_mut()
        .expect("object")
        .remove("hfov_deg");
    let m = ScanManifest::from_json(&value.to_string()).expect("parse");
    assert_eq!(m.origin, None);
    assert_eq!(m.stitch.as_ref().expect("stitch").hfov_deg, None);
    let saved: serde_json::Value = serde_json::from_str(&m.to_json().expect("json")).expect("json");
    assert!(saved.get("origin").is_none());
    assert!(saved["stitch"].get("hfov_deg").is_none());
}
