//! The scene's cache, painting order and geometry, the cameras' heights and fans, and whom the
//! question asks. Synthetic fixture only (the house of the 3D view tests).

use std::collections::{BTreeMap, BTreeSet};

use eframe::egui::{Color32, Rect, Shape, pos2, vec2};

use camdeck_geo::{Method, Source};
use camdeck_sitemap::CameraKey;
use camdeck_sitemap::model::{HeightRange, Mount, SiteFile, StructureKind};
use camdeck_sitemap::mount::SketchCue;

use super::{BLIND_ALPHA, Cache, HATCH_ALPHA, Look, Out, Sight, blind, ground, points, sync};
use crate::i18n::Lang;
use crate::i18n::map::iso::{self as say, Word};
use crate::ui::sitemap_view::canvas::{Cone, cell_fill};
use crate::ui::sitemap_view::iso::project::Iso;
use crate::ui::sitemap_view::iso::{eye, question, solid};
use crate::ui::sitemap_view::tests::blind_spot;
use crate::ui::sitemap_view::tests::iso::{YARD_AT, spatial_map, structure, yard};
use crate::ui::theme::{self, ThemeMode, contrast, palette_for};

/// No sketch placements: the owner has not moved anything on the flat map.
fn no_sketch() -> BTreeMap<CameraKey, SketchCue> {
    BTreeMap::new()
}

/// Whom the question asks on `site`, the mount estimates from its positions in.
fn asks(site: &SiteFile) -> Vec<CameraKey> {
    sync(None, site, &no_sketch()).asks
}

fn site() -> SiteFile {
    let Some(site) = spatial_map().sitemap.site else {
        panic!("a built map");
    };
    site
}

fn canvas() -> Rect {
    Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0))
}

fn look(site: &SiteFile) -> Look {
    let sights = site
        .cameras
        .keys()
        .map(|view| Sight {
            view: view.clone(),
            cone: Cone {
                yaw_deg: 0.0,
                known: true,
            },
            name: format!("{:?}", view.camera),
        })
        .collect();
    Look {
        rect: canvas(),
        palette: *theme::palette(),
        lang: Lang::En,
        sights,
        cameras: Vec::new(),
    }
}

/// `top` laid over the opaque `under`, as the painter blends premultiplied colours.
fn over(top: Color32, under: Color32) -> Color32 {
    let a = f32::from(top.a()) / 255.0;
    let mix = |t: u8, u: u8| (f32::from(t) + f32::from(u) * (1.0 - a)).round().min(255.0) as u8;
    Color32::from_rgb(
        mix(top.r(), under.r()),
        mix(top.g(), under.g()),
        mix(top.b(), under.b()),
    )
}

#[test]
fn the_blind_hatch_stands_out_in_both_themes() {
    for mode in [ThemeMode::Dark, ThemeMode::Light] {
        let p = palette_for(mode);
        let ground = cell_fill(0, p);
        let tint = over(p.warning.gamma_multiply(BLIND_ALPHA), ground);
        let hatch = over(p.warning.gamma_multiply(HATCH_ALPHA), tint);
        let ratio = contrast(hatch, tint);
        assert!(ratio >= 3.0, "{mode:?}: {ratio}");
    }
}

#[test]
fn the_scene_is_kept_until_the_map_or_the_look_changes() {
    let mut site = site();
    let mut cache: Cache = sync(None, &site, &no_sketch());
    let marked = |cache: &mut Cache, look| cache.scene(look).label.clone();
    cache.scene(look(&site));
    if let Some(scene) = cache.scene.as_mut() {
        scene.label = "kept".into();
    }
    let mut cache = sync(Some(cache), &site, &no_sketch());
    assert_eq!(marked(&mut cache, look(&site)), "kept");
    if let Some(pose) = site.cameras.values_mut().next() {
        pose.xy.value[0] += 1.0;
    }
    let mut cache = sync(Some(cache), &site, &no_sketch());
    assert_ne!(
        marked(&mut cache, look(&site)),
        "kept",
        "a moved camera rebuilds"
    );
    if let Some(scene) = cache.scene.as_mut() {
        scene.label = "kept".into();
    }
    let mut wider = look(&site);
    wider.rect = wider.rect.expand(10.0);
    assert_ne!(
        marked(&mut cache, wider),
        "kept",
        "a new canvas size rebuilds"
    );
}

#[test]
fn the_ground_then_the_blind_cells_then_the_structures_then_the_cameras_are_painted() {
    let mut site = site();
    site.blind_spots = vec![blind_spot(None)];
    let look = look(&site);
    let structures: Vec<_> = site
        .spatial
        .iter()
        .flat_map(|s| s.structures_in_effect())
        .collect();
    let iso = Iso::fit(look.rect, points(&site, &structures, &look.sights));
    let mut under = Out::new(look.rect);
    ground(&mut under, &iso, &site.grid, &look.palette);
    let grounds = under.shapes.len();
    blind(&mut under, &iso, &site, &look.palette);
    assert!(under.shapes.len() > grounds, "the fixture has blind cells");
    let mut eyes = Out::new(look.rect);
    for sight in &look.sights {
        if let Some(pose) = site.cameras.get(&sight.view) {
            eye::paint(&mut eyes, &iso, &site, sight, pose);
        }
    }
    let mut cache = sync(None, &site, &no_sketch());
    let shapes = &cache.scene(look).out.shapes;
    assert!(
        shapes.starts_with(&under.shapes),
        "ground and blind cells first"
    );
    assert!(shapes.ends_with(&eyes.shapes), "cameras last");
    assert!(
        shapes.len() > under.shapes.len() + eyes.shapes.len(),
        "structures in between"
    );
}

/// The filled faces and the dashes of one wall 4 m long painted with `height`.
fn wall_shapes(height: HeightRange) -> (usize, usize) {
    let wall = structure(9, StructureKind::Wall, &[[0.0, 0.0], [4.0, 0.0]], height);
    let iso = Iso::fit(canvas(), [[0.0, 0.0, 0.0], [4.0, 0.0, 3.0]]);
    let mut out = Out::new(canvas());
    solid::paint(&mut out, &iso, &wall, 1);
    let faces = out
        .shapes
        .iter()
        .filter(|s| matches!(s, Shape::Path(p) if p.closed && p.fill != Color32::TRANSPARENT))
        .count();
    let dashes = out
        .shapes
        .iter()
        .filter(|s| matches!(s, Shape::LineSegment { .. }))
        .count();
    (faces, dashes)
}

#[test]
fn a_sure_height_is_solid_and_a_possible_one_is_dashed() {
    let range = |min_m, max_m| HeightRange { min_m, max_m };
    let (faces, dashes) = wall_shapes(range(Some(2.0), None));
    assert!(faces > 0 && dashes == 0, "min only: {faces} {dashes}");
    let (faces, dashes) = wall_shapes(range(None, Some(2.0)));
    assert!(faces == 0 && dashes > 0, "max only: {faces} {dashes}");
    let (faces, dashes) = wall_shapes(range(Some(1.0), Some(2.0)));
    assert!(faces > 0 && dashes > 0, "both: {faces} {dashes}");
    let (faces, dashes) = wall_shapes(range(None, None));
    assert!(faces == 0 && dashes > 0, "unknown: {faces} {dashes}");
}

#[test]
fn a_zero_floor_reads_as_unknown_height() {
    let wall = structure(
        9,
        StructureKind::Wall,
        &[[0.0, 0.0], [4.0, 0.0]],
        HeightRange {
            min_m: Some(0.0),
            max_m: None,
        },
    );
    let iso = Iso::fit(canvas(), [[0.0, 0.0, 0.0], [4.0, 0.0, 3.0]]);
    let item = solid::paint(&mut Out::new(canvas()), &iso, &wall, 1);
    let label = item.map(|i| i.label).unwrap_or_default();
    let unknown = say::t(Word::HeightUnknown);
    assert!(label.contains(unknown), "{label}");
}

/// The camera Yard as the scene places it: its lens and its fan's edge, metres.
fn yard_extent(site: &SiteFile) -> Vec<[f32; 3]> {
    let look = look(site);
    let Some(sight) = look.sights.iter().find(|s| s.view.camera == yard()) else {
        panic!("Yard on the map");
    };
    let Some(pose) = site.cameras.get(&sight.view) else {
        panic!("Yard's pose");
    };
    eye::extent(site, sight, pose)
}

#[test]
fn the_height_the_owner_set_wins_over_the_mount_estimate() {
    let mut site = site();
    assert_eq!(yard_extent(&site)[0][2], 3.0, "the mount estimate");
    for (view, pose) in &mut site.cameras {
        if view.camera == yard() {
            pose.height_m.value = 5.0;
            pose.height_m.source = Source::OwnerSet;
        }
    }
    assert_eq!(yard_extent(&site)[0][2], 5.0, "the owner's height");
}

#[test]
fn a_far_seeing_camera_fan_stops_at_8_m() {
    let mut site = site();
    for pose in site.cameras.values_mut() {
        pose.tilt_deg.value = 1.0;
        pose.tilt_deg.source = Source::OwnerSet;
    }
    let points = yard_extent(&site);
    let far = points[1..]
        .iter()
        .map(|p| (p[0] - YARD_AT[0]).hypot(p[1] - YARD_AT[1]))
        .fold(0.0_f32, f32::max);
    assert!(far > 7.0 && far <= 8.0 + 1e-3, "{far}");
}

#[test]
fn nothing_is_asked_without_a_closed_building() {
    let mut site = site();
    assert_eq!(asks(&site), vec![yard()]);
    if let Some(spatial) = site.spatial.as_mut() {
        spatial.structures.retain(|s| s.kind == StructureKind::Wall);
    }
    assert!(asks(&site).is_empty());
}

#[test]
fn a_camera_with_no_estimate_clearly_placed_by_its_position_is_not_asked() {
    let mut site = site();
    if let Some(spatial) = site.spatial.as_mut() {
        spatial.mounts.clear();
    }
    for (view, pose) in &mut site.cameras {
        if view.camera == yard() {
            // Well clear of the east wall and known to 20 cm, so plainly outside the house.
            pose.xy.value = [13.0, 4.0];
            pose.xy.cov = [[0.04, 0.0], [0.0, 0.04]];
            pose.xy.source = Source::Auto(Method::SharedFeatures);
        }
    }
    assert!(asks(&site).is_empty());
    // The same spot known only to 6 m could be on either side of the house.
    for (view, pose) in &mut site.cameras {
        if view.camera == yard() {
            pose.xy.cov = [[36.0, 0.0], [0.0, 36.0]];
        }
    }
    assert_eq!(asks(&site), vec![yard()]);
}

#[test]
fn an_answered_camera_is_not_asked_and_can_be_cleared() {
    let mut site = site();
    if let Some(spatial) = site.spatial.as_mut() {
        spatial.set_mount_fact(yard(), Mount::Outdoor);
    }
    assert!(asks(&site).is_empty());
    assert_eq!(
        question::answer(&site, &yard()),
        Some(crate::i18n::map::iso::Word::Outside)
    );
    if let Some(spatial) = site.spatial.as_mut() {
        spatial.set_mount_fact(yard(), Mount::Unknown);
    }
    assert_eq!(question::answer(&site, &yard()), None);
    assert_eq!(asks(&site), vec![yard()]);
}

#[test]
fn skips_of_cameras_gone_from_the_map_are_forgotten() {
    let mut site = site();
    let mut skipped = BTreeSet::from([yard()]);
    question::forget_gone(&mut skipped, &site);
    assert_eq!(skipped, BTreeSet::from([yard()]));
    assert_eq!(question::next(&[yard()], &skipped), None);
    site.cameras.retain(|view, _| view.camera != yard());
    question::forget_gone(&mut skipped, &site);
    assert!(skipped.is_empty());
}

#[test]
fn an_unlinked_camera_with_no_estimate_is_not_asked_because_of_its_made_up_place() {
    let mut site = site();
    if let Some(spatial) = site.spatial.as_mut() {
        spatial.mounts.clear();
    }
    // Yard is unlinked: the build gave it a spot only to put it on the map, so the spot is no
    // reason to ask. The same camera with a measured spot near the wall is still asked.
    assert!(asks(&site).is_empty());
    for pose in site.cameras.values_mut() {
        pose.xy.source = Source::Auto(Method::SharedFeatures);
    }
    assert_eq!(asks(&site), vec![yard()]);
}

#[test]
fn an_unlinked_camera_whose_pictures_give_a_weak_estimate_is_still_asked() {
    let site = site();
    assert_eq!(asks(&site), vec![yard()], "the stored weak wall estimate");
}
