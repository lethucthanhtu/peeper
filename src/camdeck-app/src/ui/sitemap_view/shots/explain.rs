//! The frames that ask for and confirm a correction, and the words round the canvas: the popover
//! covers no name, the toast shows its two lines and Undo, the card that explains the question is in
//! view without scrolling, and the caption tells how to read the map.

use eframe::egui::epaint::{ClippedShape, ColorMode, RectShape};
use eframe::egui::{Rect, Shape};

use super::demo::{AREAS, CAMS, KITCHEN};
use super::drawn::{drawn, drawn_all, words};
use super::fixture;
use super::frames::Scene;
use crate::i18n::Lang;
use crate::i18n::map::badge::{OWNER_PERCENT, Word, t_in};
use crate::i18n::map::{map2d_canvas, map2d_edit as say, map2d_why};
use crate::ui::theme;

/// The box of the words `text` on the canvas.
fn find(said: &[(String, Rect)], text: &str) -> Rect {
    let found = said.iter().find(|(words, _)| words == text);
    found.unwrap_or_else(|| panic!("no {text:?} in {said:?}")).1
}

/// The smallest outlined surface that holds `inner`.
fn surface(shapes: &[ClippedShape], inner: Rect) -> Rect {
    smallest(shapes, inner, |r| r.stroke.width > 0.0)
}

/// The smallest rectangle that `fits` and holds `inner`. A frame with a shadow is a list of shapes.
fn smallest(shapes: &[ClippedShape], inner: Rect, fits: impl Fn(&RectShape) -> bool) -> Rect {
    let parts = shapes.iter().flat_map(|c| match &c.shape {
        Shape::Vec(parts) => parts.as_slice(),
        shape => std::slice::from_ref(shape),
    });
    let boxes = parts.filter_map(|shape| match shape {
        Shape::Rect(r) if fits(r) => Some(r.rect),
        _ => None,
    });
    boxes
        .filter(|r| r.contains_rect(inner))
        .min_by(|a, b| a.area().total_cmp(&b.area()))
        .expect("a surface")
}

fn name_of(n: usize, lang: Lang) -> &'static str {
    let cam = &CAMS[n];
    if lang == Lang::Vi { cam.vi } else { cam.en }
}

#[test]
fn the_popover_covers_no_name() {
    for lang in [Lang::Vi, Lang::En] {
        let (canvas, shapes) = drawn(fixture::shot(Scene::Correct, lang));
        let said = words(&shapes);
        let question = say::question_in(lang, name_of(KITCHEN, lang));
        let popover = surface(&shapes, find(&said, &question));
        assert!(canvas.contains_rect(popover), "{lang:?}: {popover:?}");
        let cameras = (0..CAMS.len()).map(|n| name_of(n, lang));
        let areas = AREAS
            .iter()
            .map(|a| if lang == Lang::Vi { a.0 } else { a.1 });
        for name in cameras.chain(areas) {
            let at = find(&said, name);
            assert!(!popover.intersects(at), "{lang:?}: {name} is covered");
        }
    }
}

#[test]
fn the_toast_shows_two_lines_and_undo_with_its_icon() {
    for lang in [Lang::Vi, Lang::En] {
        let (canvas, shapes) = drawn(fixture::shot(Scene::CorrectDone, lang));
        let said = words(&shapes);
        let title = say::corrected_title_in(lang, name_of(KITCHEN, lang), true);
        let source = say::corrected_source_in(lang, t_in(lang, Word::Owner), OWNER_PERCENT);
        let (title, source) = (find(&said, &title), find(&said, &source));
        assert!(title.bottom() <= source.top(), "{lang:?}: two lines");
        let undo = find(&said, say::undo_in(lang));
        let toast = surface(&shapes, title);
        assert!(canvas.contains_rect(toast), "{lang:?}: {toast:?}");
        assert!(toast.contains_rect(undo) && toast.contains_rect(source));
        let accent = ColorMode::Solid(theme::palette().accent);
        let icon = shapes.iter().any(|c| match &c.shape {
            Shape::Path(p) => {
                let at = c.shape.visual_bounding_rect();
                p.stroke.color == accent
                    && toast.contains_rect(at)
                    && at.right() <= undo.left()
                    && at.left() >= title.right()
            }
            _ => false,
        });
        assert!(icon, "{lang:?}: the icon stands before Undo");
    }
}

#[test]
fn the_card_about_the_question_is_in_view_without_scrolling() {
    for lang in [Lang::Vi, Lang::En] {
        for (scene, title) in [
            (Scene::Correct, map2d_why::why_title_in(lang)),
            (Scene::CorrectDone, map2d_why::change_title_in(lang)),
        ] {
            let (_, shapes) = drawn_all(fixture::shot(scene, lang));
            let head = shapes.iter().find(|c| match &c.shape {
                Shape::Text(t) => t.galley.text() == title,
                _ => false,
            });
            let head = head.unwrap_or_else(|| panic!("{scene:?} {lang:?}: no {title}"));
            let at = head.shape.visual_bounding_rect();
            let fill = theme::palette().bg_card;
            let card = smallest(&shapes, at, |r| r.fill == fill);
            let pane = head.clip_rect;
            let missing = card.bottom() - pane.bottom();
            assert!(
                pane.contains_rect(card),
                "{scene:?} {lang:?}: {missing} points of the card are below the pane"
            );
        }
    }
}

#[test]
fn the_caption_under_the_legend_tells_how_to_read_the_map() {
    for (lang, caption) in [
        (Lang::Vi, "Phía trên = hướng mốc · Tọa độ tương đối"),
        (Lang::En, "Up = reference direction · Relative coordinates"),
    ] {
        assert_eq!(map2d_canvas::caption_in(lang), caption);
        let (_, shapes) = drawn_all(fixture::shot(Scene::Placed, lang));
        find(&words(&shapes), caption);
    }
}
