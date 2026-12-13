//! A build stores each measured camera's inside/outside guess (ADR-0073); owner facts win.

use camdeck_sitemap::model::{Mount, Spatial};

use super::*;

fn key(n: u8) -> CameraKey {
    CameraKey(format!("synthetic-cam-{n}"))
}

/// An analysis of a camera whose pictures were decoded, with `sky` at the top.
fn seen(n: u8, sky: Option<f32>) -> CameraAnalysis {
    let mut a = CameraAnalysis::unmeasured(key(n));
    a.size = (640, 360);
    a.sky = sky;
    a
}

/// A previous site with a spatial section and no structure in it, so only the sky decides.
fn previous(cams: &[CameraKey]) -> SiteFile {
    let mut site = build_all(cams, &[], None, None, 1, false).expect("site");
    site.spatial = Some(Spatial::default());
    site
}

fn spatial(site: &SiteFile) -> &Spatial {
    site.spatial.as_ref().expect("spatial")
}

#[test]
fn a_build_stores_the_guess_of_a_measured_camera() {
    let cams = [key(0), key(1)];
    let old = previous(&cams);
    let site = build_all(
        &cams,
        &[seen(0, Some(0.5)), seen(1, Some(0.0))],
        None,
        Some(&old),
        2,
        false,
    )
    .expect("site");
    let mounts = &spatial(&site).mounts;
    assert_eq!(mounts[&key(0)].mount, Mount::Outdoor);
    assert!(mounts[&key(0)].confidence > 0.5);
    assert!(
        !mounts.contains_key(&key(1)),
        "no sky, no building: nothing to say"
    );
}

#[test]
fn a_build_without_a_spatial_section_adds_none() {
    let cams = [key(0)];
    let site = build_all(&cams, &[seen(0, Some(0.5))], None, None, 1, false).expect("site");
    assert_eq!(site.spatial, None);
}

#[test]
fn an_unmeasured_camera_keeps_its_guess_and_the_owner_fact_wins() {
    let cams = [key(0), key(1)];
    let both = [seen(0, Some(0.5)), seen(1, Some(0.5))];
    let mut first = build_all(&cams, &both, None, Some(&previous(&cams)), 2, false).expect("site");
    let space = first.spatial.as_mut().expect("spatial");
    space.set_mount_fact(key(0), Mount::Indoor);
    // Night now: camera 1 gave nothing usable.
    let second =
        build_all(&cams, &[seen(0, Some(0.5))], None, Some(&first), 3, false).expect("site");
    let s = spatial(&second);
    assert_eq!(s.mount_of(&key(0)), Mount::Indoor, "the owner fact wins");
    assert_eq!(
        s.mounts[&key(1)],
        spatial(&first).mounts[&key(1)],
        "kept from the last build"
    );
}
