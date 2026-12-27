//! The correction popover in small windows. Synthetic fixture only.

use camdeck_sitemap::CameraKey;
use camdeck_sitemap::model::Mount;
use eframe::egui::{Shape, accesskit::Role};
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

/// The header's tools go on in a second row instead of running off the window, with "Forget
/// learned paths" (offered while tracking is on) as well as without it.
#[test]
fn in_the_smallest_window_every_header_tool_stays_in_the_window() {
    header_tools_fit(SMALLEST);
}

/// The widths where the last tools move to the second row one after another.
#[test]
fn at_every_wider_window_every_header_tool_stays_in_the_window() {
    for width in (680..=1280).step_by(40) {
        header_tools_fit(vec2(width as f32, 720.0));
    }
}

fn header_tools_fit(size: Vec2) {
    let window = Rect::from_min_size(Pos2::ZERO, size);
    for lang in [Lang::Vi, Lang::En] {
        for tracking in [false, true] {
            let mut state = spatial_map();
            i18n::set_lang(lang);
            state.settings.detection.story_tracking = tracking;
            let harness = map_screen(state, ViewState::default(), size);
            let mut tools = vec![
                i18n::t(i18n::Key::MapNewArea),
                i18n::t(i18n::Key::MapManageAreas),
                i18n::t(i18n::Key::MapBackToGrid),
                i18n::map::map2d::rescan(),
                i18n::map::predict_view::about(),
            ];
            if tracking {
                tools.push(i18n::map::map2d::forget());
            }
            let switch = harness
                .get_by_role_and_label(Role::Switch, i18n::map::predict_view::switch())
                .rect();
            let mut boxes: Vec<Rect> = tools
                .iter()
                .map(|label| harness.get_by_role_and_label(Role::Button, label).rect())
                .collect();
            boxes.push(switch);
            let case = format!("{size:?} {lang:?} tracking {tracking}");
            for (n, tool) in boxes.iter().enumerate() {
                assert!(window.contains_rect(*tool), "{case}: {tool:?}");
                for other in &boxes[n + 1..] {
                    assert!(!tool.intersects(*other), "{case}: {tool:?} over {other:?}");
                }
            }
        }
    }
}
