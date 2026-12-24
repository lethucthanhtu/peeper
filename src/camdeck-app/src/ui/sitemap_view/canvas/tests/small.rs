//! The correction popover in small windows. Synthetic fixture only.

use camdeck_sitemap::CameraKey;
use camdeck_sitemap::model::Mount;
use eframe::egui::Shape;
use egui_kittest::kittest::Queryable;

use super::*;
use crate::i18n::Lang;
use crate::i18n::map::map2d_edit as say;

/// The smallest size the app's window can take, pixels.
const SMALLEST: Vec2 = vec2(640.0, 400.0);

/// The outlined box round the painted `title`.
fn popover(harness: &Harness, title: &str) -> Rect {
    // A frame with a shadow is a list of shapes.
    let shapes = harness.output().shapes.iter();
    let shapes = shapes.flat_map(|clipped| match &clipped.shape {
        Shape::Vec(parts) => parts.as_slice(),
        shape => std::slice::from_ref(shape),
    });
    let words = shapes.clone().find_map(|shape| match shape {
        Shape::Text(t) if t.galley.text() == title => Some(shape.visual_bounding_rect()),
        _ => None,
    });
    let words = words.expect("the title is drawn");
    let boxes = shapes.filter_map(|shape| match shape {
        Shape::Rect(r) if r.stroke.width > 0.0 && r.rect.contains_rect(words) => Some(r.rect),
        _ => None,
    });
    boxes
        .min_by(|a, b| a.area().total_cmp(&b.area()))
        .expect("the popover is drawn")
}

/// Opens the question about each camera in a window of `size`, in both languages, and gives the
/// map, the popover and the camera's marker to `check`.
fn each_popover(size: Vec2, check: impl Fn(Rect, Rect, Rect, &str)) {
    for lang in [Lang::Vi, Lang::En] {
        for (n, name) in ["Gate", "Yard"].into_iter().enumerate() {
            let state = spatial_map();
            i18n::set_lang(lang);
            let mut view = ViewState::default();
            let camera = CameraKey(format!("synthetic-cam-{n}"));
            view.correct.open(camera, Mount::Indoor, None);
            let harness = map_screen(state, view, size);
            let canvas = harness.get_by_label(i18n::map::scale::surface()).rect();
            let popover = popover(&harness, &say::question_in(lang, name));
            let marker = harness
                .query_all_by_label_contains(&format!("Camera {name}, "))
                .map(|node| node.rect())
                .find(|rect| canvas.contains_rect(*rect))
                .expect("the camera is on the map");
            check(canvas, popover, marker, &format!("{lang:?} {name}"));
        }
    }
}

#[test]
fn in_a_small_window_the_popover_stays_on_the_map_and_off_its_camera() {
    each_popover(vec2(900.0, 700.0), |canvas, popover, marker, case| {
        assert!(
            canvas.contains_rect(popover),
            "{case}: {popover:?} in {canvas:?}"
        );
        assert!(
            !popover.intersects(marker),
            "{case}: {popover:?} covers {marker:?}"
        );
    });
}

/// Here the map is lower than the popover, or too narrow to hold it beside every camera, so the
/// popover may run past the map, but not past the window.
#[test]
fn in_the_smallest_window_the_popover_stays_in_the_window_and_off_its_camera() {
    for size in [SMALLEST, vec2(SMALLEST.x, 640.0)] {
        each_popover(size, |_, popover, marker, case| {
            let window = Rect::from_min_size(Pos2::ZERO, size);
            assert!(window.contains_rect(popover), "{case}: {popover:?}");
            assert!(
                !popover.intersects(marker),
                "{case}: {popover:?} covers {marker:?}"
            );
        });
    }
}
