//! The areas of the demo site on the canvas: every name is readable where it stands, and an
//! outline is a faint dotted line until the area is picked.

use camdeck_geo::{Method, Source};
use camdeck_sitemap::pose::PoseState;
use eframe::egui::{self, Rect, Vec2};
use egui::epaint::{ClippedShape, ColorMode, Shape};

use super::demo::{AREAS, CAMS};
use super::drawn::{dashes, drawn, words};
use super::fixture::{self, Shot};
use super::frames::Scene;
use crate::i18n::Lang;
use crate::state::AppState;
use crate::ui::map::view::pill;
use crate::ui::map::zone_bar::ZoneEdit;
use crate::ui::map::zones;
use crate::ui::sitemap_view::canvas::{BLIND_ALPHA, CONE_ALPHA};
use crate::ui::sitemap_view::markers::glyph::{SELECTED_PX, SIDE_PX};
use crate::ui::sitemap_view::markers::{label, zoom};
use crate::ui::sitemap_view::{badge, mark};
use crate::ui::theme::{self, ThemeMode};

/// The scenes that show a built map.
const BUILT: [Scene; 7] = [
    Scene::Placed,
    Scene::Blind,
    Scene::Correct,
    Scene::CorrectDone,
    Scene::ScanFailed,
    Scene::LowConfidence,
    Scene::LowConfidenceTray,
];

/// The boxes of the shapes `keep` picks.
fn boxes(shapes: &[ClippedShape], keep: impl Fn(&Shape) -> bool) -> Vec<Rect> {
    let kept = shapes.iter().filter(|c| keep(&c.shape));
    kept.map(|c| c.shape.visual_bounding_rect()).collect()
}

/// The camera marks: a ring outside, a square inside.
fn marks(shapes: &[ClippedShape]) -> Vec<Rect> {
    boxes(shapes, |s| match s {
        Shape::Circle(o) => o.radius == SIDE_PX * 0.5,
        Shape::Rect(r) => r.stroke.width > 0.0 && r.rect.size().round() == Vec2::splat(SIDE_PX),
        _ => false,
    })
}

/// The heads of the arrows of the guessed headings.
fn arrow_heads(shapes: &[ClippedShape]) -> Vec<Rect> {
    let faded = theme::palette().accent.gamma_multiply(mark::GUESS_ALPHA);
    boxes(shapes, |s| match s {
        Shape::Path(p) => p.closed && p.stroke.color == ColorMode::Solid(faded),
        _ => false,
    })
}

/// Checks every area name of the map `shot` draws: whole, inside the canvas, and clear of the
/// camera marks, their rings and arrows, the zoom buttons, the pills and all other words.
fn assert_area_names_are_clear(shot: Shot, lang: Lang, what: &str) -> Vec<ClippedShape> {
    let site = shot.state.sitemap.site.as_ref().expect("a built map");
    let mut placed = Vec::new();
    for (n, cam) in CAMS.iter().enumerate() {
        let view = fixture::view_of(&shot.state, n);
        placed.extend(badge::drawn_at(site, &view.camera).map(|_| cam));
    }
    let (canvas, shapes) = drawn(shot);
    let said = words(&shapes);
    let marks = marks(&shapes);
    assert_eq!(marks.len(), placed.len(), "{what}: every mark is found");
    let pills = boxes(&shapes, |s| match s {
        Shape::Rect(r) => r.stroke.width > 0.0 && r.rect.height().round() == pill::H,
        _ => false,
    });
    for cam in placed {
        let name = if lang == Lang::Vi { cam.vi } else { cam.en };
        let on_pill = |at: &Rect| pills.iter().any(|p| p.contains_rect(*at));
        let named = said.iter().any(|(text, at)| text == name && on_pill(at));
        assert!(named, "{what}: the pill of {name} is not found");
    }
    let mut covers = [marks, pills, arrow_heads(&shapes)].concat();
    covers.push(zoom::stack(canvas));
    covers.extend(boxes(&shapes, |s| match s {
        Shape::Circle(o) => o.radius == SELECTED_PX * 0.5,
        _ => false,
    }));
    for (vi, en, _) in AREAS {
        let name = if lang == Lang::Vi { vi } else { en };
        let found = said.iter().find(|(text, _)| text == name);
        let (_, at) = found.unwrap_or_else(|| panic!("{what}: no {name}"));
        assert!(canvas.contains_rect(*at), "{what}: {name} is cut off");
        for cover in &covers {
            assert!(!at.intersects(*cover), "{what}: {name} is under {cover:?}");
        }
        for (other, there) in said.iter().filter(|(text, _)| text != name) {
            assert!(!at.intersects(*there), "{what}: {name} covers {other}");
        }
    }
    shapes
}

#[test]
fn every_area_name_is_readable_on_every_built_map() {
    for scene in BUILT {
        for lang in [Lang::Vi, Lang::En] {
            let what = format!("{scene:?} {lang:?}");
            assert_area_names_are_clear(fixture::shot(scene, lang), lang, &what);
        }
    }
}

/// The placed map with the camera of each area selected in turn, as its mark then reaches
/// furthest, after `change` set which way the cameras look.
fn assert_clear_with_each_selected(what: &str, heads: usize, change: impl Fn(&mut AppState)) {
    for lang in [Lang::Vi, Lang::En] {
        for (_, area, cams) in AREAS {
            let mut shot = fixture::shot(Scene::Placed, lang);
            change(&mut shot.state);
            shot.view.selected = Some(fixture::view_of(&shot.state, cams[0]));
            let what = format!("{what}, {area} selected, {lang:?}");
            let shapes = assert_area_names_are_clear(shot, lang, &what);
            assert_eq!(arrow_heads(&shapes).len(), heads, "{what}: arrows");
        }
    }
}

#[test]
fn an_area_name_keeps_off_the_arrow_of_a_guessed_heading() {
    for yaw_deg in (0..360).step_by(45) {
        assert_clear_with_each_selected(&format!("{yaw_deg} degrees"), CAMS.len(), |state| {
            let site = state.sitemap.site.as_mut().expect("a built map");
            for pose in site.cameras.values_mut() {
                pose.yaw_deg.value = yaw_deg as f32;
                pose.yaw_deg.source = Source::Auto(Method::Transit);
            }
        });
    }
}

#[test]
fn an_area_name_keeps_off_the_question_mark_of_an_unknown_heading() {
    assert_clear_with_each_selected("unknown", 0, |state| {
        let site = state.sitemap.site.as_ref().expect("a built map");
        let since = std::time::Instant::now();
        let unknown = site.cameras.keys().cloned();
        let unknown = unknown.map(|view| (view, PoseState::Unknown { since }));
        state.sitemap.poses.extend(unknown);
    });
}

#[test]
fn an_area_name_reads_on_a_named_blind_spot_under_cones() {
    for mode in [ThemeMode::Dark, ThemeMode::Light] {
        theme::set_mode(mode);
        let p = theme::palette();
        let cone = p.accent.gamma_multiply(CONE_ALPHA);
        let mut under = p.bg_app.blend(p.warning.gamma_multiply(BLIND_ALPHA));
        for cones in 0..4 {
            let ratio = theme::contrast(p.text_faint, under.blend(label::area_ground()));
            assert!(ratio >= 4.5, "{mode:?}, {cones} cones: only {ratio:.2}:1");
            under = under.blend(cone);
        }
    }
    theme::set_mode(ThemeMode::Dark);

    let (_, shapes) = drawn(fixture::shot(Scene::Blind, Lang::En));
    let said = words(&shapes);
    for (_, name, _) in AREAS {
        let (_, at) = said.iter().find(|(text, _)| text == name).expect("a name");
        let on_ground = shapes.iter().any(|c| match &c.shape {
            Shape::Rect(r) => r.fill == label::area_ground() && r.rect.contains_rect(*at),
            _ => false,
        });
        assert!(on_ground, "{name} has no ground");
    }
}

#[test]
fn an_area_outline_is_dotted_until_the_area_is_picked() {
    let solid = |shapes: &[ClippedShape]| {
        let accent = theme::palette().accent;
        let lines = shapes.iter().filter(|c| match &c.shape {
            Shape::Rect(r) => r.stroke.color == accent && r.rect.height() > SELECTED_PX,
            _ => false,
        });
        lines.count()
    };
    let (_, shapes) = drawn(fixture::shot(Scene::Placed, Lang::En));
    let dots = dashes(&shapes, zones::dotted_colour()).len();
    assert!(dots > 100, "only {dots} dots");
    assert_eq!(solid(&shapes), 0, "no area is picked");

    let mut shot = fixture::shot(Scene::Placed, Lang::En);
    let site = shot.state.sitemap.site.as_ref().expect("a built map");
    let (areas, _) = crate::sitemap::zones::zones(&shot.state, site);
    shot.view.zone = Some(ZoneEdit::new(&areas[0], egui::Id::unique("opener")));
    let (_, shapes) = drawn(shot);
    assert_eq!(solid(&shapes), 1, "the picked area has a whole line");
    let left = dashes(&shapes, zones::dotted_colour()).len();
    assert!(left < dots, "the picked area is not dotted too");
}
