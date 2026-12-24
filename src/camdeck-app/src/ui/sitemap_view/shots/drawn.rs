//! What the canvas of the demo site draws: every camera named inside the canvas, a blind spot
//! named only where the owner named or picked it, no box round the site, and cones of a known
//! reach.

use camdeck_geo::ConfidenceLabel;
use camdeck_geo::{Method, Source};
use camdeck_sitemap::model::BlindSpotEntry;
use camdeck_sitemap::pose::CameraPose;
use eframe::egui::{self, Color32, Pos2, Rect};
use egui::epaint::{ClippedShape, Shape};
use egui_kittest::kittest::Queryable;

use super::demo::{CAMS, GATE, SPOTS};
use super::fixture::{self, Shot};
use super::frames::Scene;
use crate::i18n::map::map2d_canvas as say;
use crate::i18n::map::map2d_sweep as sweep;
use crate::i18n::map::scale;
use crate::i18n::{self, Lang};
use crate::sitemap::reach_m;
use crate::ui::grid::GridMemory;
use crate::ui::map::sketch::Map2dState;
use crate::ui::shell::tests::NoTiles;
use crate::ui::sitemap_view::canvas::{BLIND_ALPHA, EDGE_ALPHA, FOUND_ALPHA};
use crate::ui::sitemap_view::markers::glyph::{SELECTED_PX, SIDE_PX};
use crate::ui::sitemap_view::{badge, canvas, mark};
use crate::ui::theme;

/// The shapes drawn wholly or partly on the canvas in `shot`, and the canvas's rectangle.
pub(super) fn drawn(shot: Shot) -> (Rect, Vec<ClippedShape>) {
    let (rect, mut shapes) = drawn_all(shot);
    shapes.retain(|c| rect.intersects(c.shape.visual_bounding_rect()));
    (rect, shapes)
}

/// Every shape of the window in `shot`, and the canvas's rectangle.
pub(super) fn drawn_all(shot: Shot) -> (Rect, Vec<ClippedShape>) {
    let Shot { state, mut view } = shot;
    let mut sketch = Map2dState::default();
    let mut grid = GridMemory::default();
    let mut harness = egui_kittest::Harness::builder()
        .with_size(egui::vec2(1440.0, 900.0))
        .with_context_setup(|ctx| {
            ctx.options_mut(|o| o.warn_on_id_clash = false);
            i18n::install_fonts(ctx);
            theme::install(ctx);
            crate::ui::map::install(ctx);
        })
        .build_ui(move |ui| {
            crate::ui::map::show(ui, &state, &NoTiles, &mut sketch, &mut view, &mut grid);
        });
    harness.run_steps(3);
    let rect = harness.get_by_label(scale::surface()).rect();
    (rect, harness.output().shapes.clone())
}

/// The words on the canvas, each with its box; words cut off by the clip rectangle are left out.
pub(super) fn words(shapes: &[ClippedShape]) -> Vec<(String, Rect)> {
    shapes
        .iter()
        .filter_map(|c| match &c.shape {
            Shape::Text(t) => Some((
                t.galley.text().to_owned(),
                c.shape.visual_bounding_rect(),
                c.clip_rect,
            )),
            _ => None,
        })
        .filter(|(_, at, clip)| clip.contains_rect(*at))
        .map(|(text, at, _)| (text, at))
        .collect()
}

#[test]
fn the_placed_demo_cameras_have_the_mockups_cones_and_levels() {
    let shot = fixture::shot(Scene::Placed, Lang::En);
    let site = shot.state.sitemap.site.as_ref().expect("a built map");
    let (mut good, mut fair) = (0, 0);
    for (view, pose) in &site.cameras {
        let cam = CAMS.iter().find(|c| c.at == pose.xy.value).expect("a cam");
        let reach = reach_m(pose);
        assert!((reach - cam.reach).abs() < 0.1, "{}: {reach} m", cam.en);
        assert!(!canvas::unsure(site, pose), "{} is unsure", cam.en);
        match badge::position(site, &view.camera, pose).map(|b| b.level) {
            Ok(ConfidenceLabel::Good) => good += 1,
            Ok(ConfidenceLabel::Fair) => fair += 1,
            _ => panic!("{} is not on the map", cam.en),
        }
    }
    assert_eq!((good, fair), (3, 4));
}

#[test]
fn every_camera_is_named_inside_the_canvas_and_no_name_covers_another() {
    for scene in [Scene::Placed, Scene::Blind] {
        let (canvas, shapes) = drawn(fixture::shot(scene, Lang::En));
        let said = words(&shapes);
        let names: Vec<_> = CAMS
            .iter()
            .map(|cam| {
                let found = said.iter().find(|(text, _)| text == cam.en);
                found.unwrap_or_else(|| panic!("{scene:?}: no {}", cam.en))
            })
            .collect();
        for (i, (name, at)) in names.iter().enumerate() {
            assert!(canvas.contains_rect(*at), "{scene:?}: {name} is cut off");
            for (other, there) in &names[i + 1..] {
                assert!(!at.intersects(*there), "{scene:?}: {name} covers {other}");
            }
        }
    }
}

#[test]
fn a_blind_spot_is_named_only_when_the_owner_named_it() {
    let pills = |scene| {
        let (canvas, shapes) = drawn(fixture::shot(scene, Lang::En));
        words(&shapes)
            .into_iter()
            .filter(|(text, at)| canvas.contains_rect(*at) && text.starts_with(say::drawn_spot()))
            .map(|(text, _)| text)
            .collect::<Vec<_>>()
    };
    assert!(pills(Scene::Placed).is_empty());
    let named = pills(Scene::Blind);
    for spot in &SPOTS {
        let words = format!("{} · {}", say::drawn_spot(), spot.en);
        assert!(named.contains(&words), "{words} not in {named:?}");
    }
    assert_eq!(named.len(), SPOTS.len());
}

/// How many cells on the canvas are tinted as a blind spot at `alpha`.
fn tinted(shapes: &[ClippedShape], alpha: f32) -> usize {
    let tint = theme::palette().warning.gamma_multiply(alpha);
    let cells = shapes.iter().filter(|c| match &c.shape {
        Shape::Rect(r) => r.fill == tint,
        _ => false,
    });
    cells.count()
}

#[test]
fn a_spot_the_build_found_is_fainter_than_one_the_owner_named() {
    let (_, shapes) = drawn(fixture::shot(Scene::Placed, Lang::En));
    assert_eq!(tinted(&shapes, BLIND_ALPHA), 0, "no spot is named here");
    assert!(
        tinted(&shapes, FOUND_ALPHA) > 0,
        "a found spot is still shown"
    );
    let (_, shapes) = drawn(fixture::shot(Scene::Blind, Lang::En));
    assert!(tinted(&shapes, BLIND_ALPHA) > 0, "a named spot is strong");
}

#[test]
fn a_picked_blind_spot_without_a_name_gets_its_number() {
    let mut shot = fixture::shot(Scene::Blind, Lang::En);
    let site = shot.state.sitemap.site.as_mut().expect("a built map");
    // This one stands between the cameras, so the fitted view shows it without its name too.
    let is_inside = |s: &BlindSpotEntry| s.name.as_deref() == Some(SPOTS[0].en);
    let at = site.blind_spots.iter().position(is_inside);
    let at = at.expect("the spot inside the house");
    let spot = &mut site.blind_spots[at];
    spot.name = None;
    shot.view.spot = Some(spot.key);
    let (_, shapes) = drawn(shot);
    let number = format!("Blind spot {}", at + 1);
    let said = words(&shapes);
    assert!(said.iter().any(|(text, _)| *text == number), "no {number}");
}

#[test]
fn no_box_is_drawn_round_the_site() {
    let (canvas, shapes) = drawn(fixture::shot(Scene::Placed, Lang::En));
    let half = canvas.area() * 0.25;
    let boxed = shapes.iter().any(|c| match &c.shape {
        Shape::Rect(r) => {
            canvas.contains_rect(r.rect)
                && r.rect.area() > half
                && r.stroke.width > 0.0
                && r.stroke.color != Color32::TRANSPARENT
        }
        _ => false,
    });
    assert!(!boxed, "a bordered box reads as a wall of a room");
}

/// The rings of `radius` on the canvas in `colour`.
fn rings(shapes: &[ClippedShape], radius: f32, colour: Color32) -> usize {
    shapes
        .iter()
        .filter(|c| match &c.shape {
            Shape::Circle(o) => o.radius == radius && o.stroke.color == colour,
            _ => false,
        })
        .count()
}

#[test]
fn an_indoor_camera_is_a_green_square_and_the_selected_one_has_a_ring() {
    let p = theme::palette();
    let (_, shapes) = drawn(fixture::shot(Scene::Placed, Lang::En));
    let squares = shapes.iter().filter(|c| match &c.shape {
        Shape::Rect(r) => {
            r.rect.size() == egui::Vec2::splat(SIDE_PX)
                && r.fill == p.bg_card
                && r.stroke.color == p.success
        }
        _ => false,
    });
    assert_eq!(squares.count(), CAMS.iter().filter(|c| c.indoor).count());
    let outdoor = CAMS.iter().filter(|c| !c.indoor).count();
    assert_eq!(rings(&shapes, SIDE_PX * 0.5, p.accent), outdoor);
    assert_eq!(
        rings(&shapes, SELECTED_PX * 0.5, p.white),
        1,
        "Gate is selected"
    );
    let (_, shapes) = drawn(fixture::shot(Scene::Blind, Lang::En));
    assert_eq!(
        rings(&shapes, SELECTED_PX * 0.5, p.white),
        0,
        "none is selected"
    );
}

#[test]
fn the_open_camera_has_the_ring_after_a_failed_scan() {
    let (_, shapes) = drawn(fixture::shot(Scene::ScanFailed, Lang::En));
    let ring = theme::palette().white;
    assert_eq!(rings(&shapes, SELECTED_PX * 0.5, ring), 1);
}

/// The ends of the straight pieces of `colour` on the canvas, such as the dashes of a line.
pub(super) fn dashes(shapes: &[ClippedShape], colour: Color32) -> Vec<[Pos2; 2]> {
    let pieces = shapes.iter().filter_map(|c| match &c.shape {
        Shape::LineSegment { points, stroke } if stroke.color == colour => Some(*points),
        _ => None,
    });
    pieces.collect()
}

/// The `placed` map, where Gate is selected, with the pose of Gate changed by `edit`.
fn with_gate(edit: impl Fn(&mut CameraPose)) -> Shot {
    let mut shot = fixture::shot(Scene::Placed, Lang::En);
    let site = shot.state.sitemap.site.as_mut().expect("a built map");
    let poses = site.cameras.values_mut();
    poses.filter(|p| p.xy.value == CAMS[GATE].at).for_each(edit);
    shot
}

/// The centre of the ring round the selected camera.
fn selected_at(shapes: &[ClippedShape]) -> Pos2 {
    let white = theme::palette().white;
    let ring = shapes.iter().find_map(|c| match &c.shape {
        Shape::Circle(o) if o.radius == SELECTED_PX * 0.5 && o.stroke.color == white => {
            Some(o.center)
        }
        _ => None,
    });
    ring.expect("a selected camera")
}

#[test]
fn a_cone_of_an_unsure_reach_has_a_dashed_edge() {
    let edge = theme::palette().accent.gamma_multiply(EDGE_ALPHA);
    let (_, shapes) = drawn(with_gate(|_| {}));
    assert!(dashes(&shapes, edge).is_empty(), "every reach is known");
    let (_, shapes) = drawn(with_gate(|pose| pose.height_m.cov = 100.0));
    assert!(!dashes(&shapes, edge).is_empty(), "Gate's height is rough");
}

#[test]
fn a_guessed_arrow_starts_outside_the_rings_of_the_selected_camera() {
    let guess = |pose: &mut CameraPose| pose.yaw_deg.source = Source::Auto(Method::Transit);
    let (_, shapes) = drawn(with_gate(guess));
    let gate = selected_at(&shapes);
    let faded = theme::palette().accent.gamma_multiply(mark::GUESS_ALPHA);
    let shaft = dashes(&shapes, faded);
    assert!(!shaft.is_empty(), "a guessed heading has an arrow");
    for p in shaft.iter().flatten() {
        assert!(p.distance(gate) > SELECTED_PX * 0.5, "{p:?} is on a ring");
    }
}

#[test]
fn a_camera_turning_over_a_saved_map_keeps_the_map_and_its_turning_ranges() {
    let (canvas, shapes) = drawn_all(fixture::shot(Scene::ScanningPtz, Lang::En));
    let said = words(&shapes);
    for cam in &CAMS {
        let on_map = |(t, at): &(String, Rect)| t == cam.en && canvas.contains_rect(*at);
        assert!(said.iter().any(on_map), "no {}", cam.en);
    }
    // The legend is a row under the canvas.
    let legend = said.iter().any(|(t, _)| t == sweep::sweep_range());
    assert!(legend, "no legend row for the ranges");
}
