//! Build map puts every camera in the site file, measured or not.

use camdeck_geo::Source;
use camdeck_sitemap::model::{OwnerEdit, PanReach};

use super::*;

fn key(n: u8) -> CameraKey {
    CameraKey(format!("synthetic-cam-{n}"))
}

fn home(n: u8) -> ViewKey {
    ViewKey {
        camera: key(n),
        view: View::Home,
    }
}

/// An analysis of a camera whose pictures were decoded.
fn seen(n: u8) -> CameraAnalysis {
    let mut a = CameraAnalysis::unmeasured(key(n));
    a.size = (640, 360);
    a
}

#[test]
fn every_camera_is_in_the_site_even_without_a_picture() {
    let cams: Vec<CameraKey> = (0..4).map(key).collect();
    let site = build_all(&cams, &[seen(2)], None, 1, false).expect("site");

    assert_eq!(site.cameras.len(), 4);
    for n in 0..4 {
        assert!(site.cameras.contains_key(&home(n)), "camera {n} is missing");
    }
    // The cameras that were not measured sit apart on the unlinked row, drawn Low.
    for n in [0, 1, 3] {
        assert_eq!(site.cameras[&home(n)].xy.source, Source::Default);
    }
    let mut spots: Vec<[f32; 2]> = site.cameras.values().map(|p| p.xy.value).collect();
    spots.sort_by(|a, b| a[0].total_cmp(&b[0]));
    spots.dedup();
    assert_eq!(spots.len(), 4, "two cameras were drawn on one spot");
}

#[test]
fn the_origin_is_a_camera_that_was_seen() {
    let cams = [key(0), key(1)];
    let site = build_all(&cams, &[seen(1)], None, 1, false).expect("site");
    assert_eq!(site.origin.camera, key(1));
}

#[test]
fn a_camera_without_a_picture_keeps_its_place_and_the_owner_edits() {
    let cams = [key(0), key(1)];
    let mut first = build_all(&cams, &[seen(0), seen(1)], None, 1, false).expect("site");
    first.set_edit(home(1), OwnerEdit::CameraPosition([12.0, 3.0]));
    first.set_edit(home(1), OwnerEdit::CameraHeight(5.0));
    regrid(&mut first);

    // Night now: camera 1 gave nothing usable.
    let second = build_all(&cams, &[seen(0)], Some(&first), 2, false).expect("site");

    let pose = &second.cameras[&home(1)];
    assert_eq!(pose.xy.value, [12.0, 3.0]);
    assert_eq!(pose.height_m.value, 5.0);
    assert_eq!(second.edits, first.edits);
}

#[test]
fn no_camera_at_all_is_no_map() {
    assert!(build_all(&[], &[], None, 1, false).is_none());
}

#[test]
fn a_new_origin_puts_old_places_on_the_unlinked_row_with_their_edits() {
    let cams = [key(0), key(1)];
    let mut first = build_all(&cams, &[seen(0), seen(1)], None, 1, false).expect("site");
    first.set_edit(home(0), OwnerEdit::CameraHeight(4.0));
    regrid(&mut first);
    assert_eq!(first.origin.camera, key(0));

    // Only camera 1 was seen: it anchors the new frame, so camera 0's old place no longer fits.
    let second = build_all(&cams, &[seen(1)], Some(&first), 2, false).expect("site");

    assert_eq!(second.origin.camera, key(1));
    let pose = &second.cameras[&home(0)];
    assert_eq!(pose.xy.source, Source::Default);
    assert_eq!(pose.height_m.value, 4.0);
    assert_eq!(second.edits, first.edits);
}

#[test]
fn an_origin_that_left_the_site_is_not_brought_back() {
    let first = build_all(&[key(0), key(1)], &[seen(0), seen(1)], None, 1, false).expect("site");
    let cams = [key(1), key(2)];
    let second = build_all(&cams, &[], Some(&first), 2, false).expect("site");
    assert!(cams.contains(&second.origin.camera));
}

#[test]
fn an_offline_camera_without_a_place_is_not_added() {
    let cams: Vec<CameraKey> = (0..3).map(key).collect();
    let first = build_all(&cams[..2], &[seen(0), seen(1)], None, 1, false).expect("site");

    let kept = without_new_offline(&cams, &[key(2)], Some(&first));
    let second = build_all(&kept, &[seen(0), seen(1)], Some(&first), 2, false).expect("site");

    assert!(!second.cameras.contains_key(&home(2)));
    assert_eq!(second.cameras.len(), 2);
}

#[test]
fn an_offline_camera_with_a_place_keeps_it_and_the_owner_edits() {
    let cams = [key(0), key(1)];
    let mut first = build_all(&cams, &[seen(0), seen(1)], None, 1, false).expect("site");
    first.set_edit(home(1), OwnerEdit::CameraPosition([12.0, 3.0]));
    first.set_edit(home(1), OwnerEdit::CameraHeight(5.0));
    regrid(&mut first);

    // Camera 1 is offline now: it is not measured, and not lost.
    let kept = without_new_offline(&cams, &[key(1)], Some(&first));
    let second = build_all(&kept, &[seen(0)], Some(&first), 2, false).expect("site");

    let pose = &second.cameras[&home(1)];
    assert_eq!(pose.xy.value, [12.0, 3.0]);
    assert_eq!(pose.height_m.value, 5.0);
    assert_eq!(second.edits, first.edits);
}

#[test]
fn with_no_camera_offline_the_list_is_unchanged() {
    let cams: Vec<CameraKey> = (0..3).map(key).collect();
    assert_eq!(without_new_offline(&cams, &[], None), cams);
}

#[test]
fn a_first_build_of_offline_and_online_cameras_leaves_the_offline_out() {
    let cams: Vec<CameraKey> = (0..3).map(key).collect();
    let kept = without_new_offline(&cams, &[key(1)], None);
    assert_eq!(kept, [key(0), key(2)]);
}

#[test]
fn a_camera_without_a_picture_gets_the_field_of_view_its_last_scan_measured() {
    let cams = [key(0)];
    let mut old = build_all(&cams, &[], None, 1, false).expect("site");
    let reach = PanReach::from_scan(-90.0, 90.0, 1.0, false).expect("a reach");
    assert!(old.set_reach(key(0), reach.with_hfov(Some(62.0))));
    let site = build_all(&cams, &[], Some(&old), 2, false).expect("site");
    assert_eq!(site.cameras[&home(0)].hfov_deg.value, 62.0);
}
