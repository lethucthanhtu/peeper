//! The rings of a camera on the canvas, as in the mockup: a dashed one when it can turn, a white one
//! when it is selected, and neither says the other.

use eframe::egui::epaint::{ClippedShape, Shape};
use eframe::egui::{Color32, Pos2, Vec2};

use super::demo::{CAMS, GARDEN, GATE, KITCHEN};
use super::drawn::{dashes, drawn};
use super::fixture;
use super::frames::Scene;
use crate::i18n::Lang;
use crate::ui::sitemap_view::markers::glyph::{DASHED_R, SELECTED_PX, SIDE_PX};
use crate::ui::theme;

/// Where the camera glyphs are and their colour.
fn glyphs(shapes: &[ClippedShape]) -> Vec<(Pos2, Color32)> {
    let ground = theme::palette().bg_card;
    let glyph = |c: &ClippedShape| match &c.shape {
        Shape::Rect(r) if r.rect.size() == Vec2::splat(SIDE_PX) && r.fill == ground => {
            Some((r.rect.center(), r.stroke.color))
        }
        Shape::Circle(o) if o.radius == SIDE_PX * 0.5 && o.fill == ground => {
            Some((o.center, o.stroke.color))
        }
        _ => None,
    };
    shapes.iter().filter_map(glyph).collect()
}

/// Whether the glyph at `at` has the dashed ring in its own `colour`.
fn dashed(shapes: &[ClippedShape], (at, colour): (Pos2, Color32)) -> bool {
    let ends = dashes(shapes, colour);
    let on_ring = |p: &&Pos2| (p.distance(at) - DASHED_R).abs() < 0.5;
    ends.iter().flatten().filter(on_ring).count() > 20
}

/// Whether the glyph at `at` has the white ring.
fn selected(shapes: &[ClippedShape], (at, _): (Pos2, Color32)) -> bool {
    let white = theme::palette().white;
    shapes.iter().any(|c| match &c.shape {
        Shape::Circle(o) => {
            o.center == at && o.radius == SELECTED_PX * 0.5 && o.stroke.color == white
        }
        _ => false,
    })
}

/// The rings of every camera of `scene`: (dashed, white), in the order of `CAMS`.
fn rings(scene: Scene) -> Vec<(bool, bool)> {
    let shot = fixture::shot(scene, Lang::En);
    let site = shot.state.sitemap.site.as_ref().expect("a built map");
    // The markers are painted in the order of the map.
    let order: Vec<usize> = site
        .cameras
        .values()
        .map(|pose| {
            let at = CAMS.iter().position(|c| c.at == pose.xy.value);
            at.expect("a demo camera")
        })
        .collect();
    let (_, shapes) = drawn(shot);
    let glyphs = glyphs(&shapes);
    assert_eq!(glyphs.len(), order.len(), "every camera is drawn");
    let mut out = vec![(false, false); CAMS.len()];
    for (n, glyph) in order.into_iter().zip(glyphs) {
        out[n] = (dashed(&shapes, glyph), selected(&shapes, glyph));
    }
    out
}

/// What the mockup draws when only the camera `picked` is selected.
fn expected(picked: Option<usize>) -> Vec<(bool, bool)> {
    let ptz = [GATE, GARDEN];
    let of = |n| (ptz.contains(&n), picked == Some(n));
    (0..CAMS.len()).map(of).collect()
}

#[test]
fn a_camera_that_can_turn_has_the_dashed_ring_selected_or_not() {
    assert_eq!(rings(Scene::Placed), expected(Some(GATE)));
    assert_eq!(rings(Scene::Blind), expected(None));
}

#[test]
fn a_selected_camera_that_cannot_turn_has_the_white_ring_only() {
    assert_eq!(rings(Scene::CorrectDone), expected(Some(KITCHEN)));
}
