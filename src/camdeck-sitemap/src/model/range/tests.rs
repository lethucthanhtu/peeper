use super::*;

fn measured(left: f32, right: f32, span: Option<f32>) -> PanRange {
    PanRange {
        left_limit: Some(left),
        right_limit: Some(right),
        span_deg: span,
        left_deg: None,
        full_turn: false,
        source: RangeSource::Pictures,
    }
}

#[test]
fn degrees_per_unit_come_from_the_measured_span() {
    // 340 degrees between -0.5 and 0.5: 340 degrees per unit.
    assert!((measured(-0.5, 0.5, Some(340.0)).deg_per_unit() - 340.0).abs() < 0.01);
    // Without degrees, or without a range, the default stays.
    assert_eq!(
        measured(-0.5, 0.5, None).deg_per_unit(),
        DEFAULT_DEG_PER_UNIT
    );
    assert_eq!(
        measured(0.2, 0.2, Some(90.0)).deg_per_unit(),
        DEFAULT_DEG_PER_UNIT
    );
    assert_eq!(PanRange::full_turn().deg_per_unit(), DEFAULT_DEG_PER_UNIT);
    assert_eq!(deg_per_unit(None), DEFAULT_DEG_PER_UNIT);
}

#[test]
fn the_right_share_is_what_the_left_leaves() {
    let mut r = measured(-1.0, 1.0, Some(340.0));
    assert_eq!(r.right_deg(), None);
    r.left_deg = Some(170.0);
    assert_eq!(r.right_deg(), Some(170.0));
}

#[test]
fn an_old_style_range_without_optional_fields_loads() {
    let r: PanRange = serde_json::from_str(r#"{"source":"positions"}"#).expect("loads");
    assert_eq!(r.left_limit, None);
    assert!(!r.full_turn);
}

/// The shared two-camera site of the model tests.
fn site() -> crate::model::SiteFile {
    crate::model::tests::site()
}

fn cam(name: &str) -> crate::key::CameraKey {
    crate::key::CameraKey(name.to_string())
}

#[test]
fn a_range_is_kept_for_a_camera_on_the_map_and_survives_a_rebuild() {
    let mut s = site();
    let r = measured(-1.0, 1.0, Some(340.0));
    assert!(s.set_range(cam("a"), r));
    assert!(!s.set_range(cam("not-on-the-map"), r));
    assert!((s.deg_per_unit(&cam("a")) - 170.0).abs() < 0.01);
    assert_eq!(s.deg_per_unit(&cam("b")), DEFAULT_DEG_PER_UNIT);
    let rebuilt = s.rebuilt(site());
    assert_eq!(rebuilt.ranges.get(&cam("a")), Some(&r));
    let mut moved = rebuilt;
    moved.rekey(&cam("a"), &cam("z"));
    assert_eq!(moved.ranges.get(&cam("z")), Some(&r));
}

#[test]
fn a_site_file_from_before_ranges_opens_and_writes_none() {
    let bytes = site().to_bytes().expect("encodes");
    let text = String::from_utf8(bytes.clone()).expect("utf-8");
    assert!(!text.contains("\"ranges\""), "an empty list is not written");
    let opened = crate::model::SiteFile::from_bytes(&bytes).expect("opens");
    assert!(opened.file.ranges.is_empty());
}
