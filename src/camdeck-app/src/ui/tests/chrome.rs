//! The colours and seams of the window's chrome, read from the shapes the real [`draw`] paints:
//! the toolbar, the rail and the camera list are one `bg_panel` surface, and one 1 px `border`
//! line marks the top and left edge of the stage.

use camdeck_config::model::ThemePref;
use eframe::egui::{Color32, Pos2, Rect, Shape, epaint::ClippedShape, pos2, vec2};

use super::*;
use crate::ui::shell::tests::{SCREEN, playback_of};

/// Border-coloured lines at least this long are seams; card outlines and dividers are shorter.
const SEAM_MIN: f32 = 400.0;
const LINE: f32 = 1.0;

/// The shapes of a settled frame of the whole window.
fn painted(state: &AppState, sidebar_open: bool) -> Vec<Shape> {
    let mut ui_state = UiState {
        sidebar_open,
        ..UiState::default()
    };
    let mut whole = WholeFrame::new();
    for i in 0..4 {
        whole.run(f64::from(i), Vec::new(), state, &mut ui_state);
    }
    let mut flat = Vec::new();
    for ClippedShape { shape, .. } in whole.shapes {
        flatten(shape, &mut flat);
    }
    flat
}

fn flatten(shape: Shape, out: &mut Vec<Shape>) {
    match shape {
        Shape::Vec(v) => v.into_iter().for_each(|s| flatten(s, out)),
        s => out.push(s),
    }
}

/// The fill on top at `at`.
fn fill_at(shapes: &[Shape], at: Pos2) -> Option<Color32> {
    shapes.iter().rev().find_map(|s| match s {
        Shape::Rect(r) if r.fill.a() > 0 && r.rect.contains(at) => Some(r.fill),
        _ => None,
    })
}

/// Every seam in the border colour, as the area it covers, except those inside `stage`.
fn seams(shapes: &[Shape], stage: Rect) -> Vec<Rect> {
    let border = theme::palette().border;
    let mut lines = Vec::new();
    for s in shapes {
        match s {
            Shape::LineSegment { points, stroke } if stroke.color == border => {
                let half = stroke.width / 2.0;
                let line = Rect::from_two_pos(points[0], points[1]);
                let across = if line.width() > line.height() {
                    vec2(0.0, half)
                } else {
                    vec2(half, 0.0)
                };
                lines.push(line.expand2(across));
            }
            Shape::Rect(r) => {
                if r.fill == border {
                    lines.push(r.rect);
                }
                if r.stroke.color == border && r.stroke.width > 0.0 {
                    let (b, w) = (r.rect, r.stroke.width);
                    lines.extend([
                        b.with_max_y(b.top() + w),
                        b.with_min_y(b.bottom() - w),
                        b.with_max_x(b.left() + w),
                        b.with_min_x(b.right() - w),
                    ]);
                }
            }
            _ => {}
        }
    }
    let content = stage.shrink(2.0 * LINE);
    lines.retain(|l| l.size().max_elem() >= SEAM_MIN && !content.contains_rect(*l));
    lines
}

/// The stage of a window whose chrome ends `left` points from the left edge.
fn stage(left: f32) -> Rect {
    Rect::from_min_max(pos2(left, size::TOOLBAR_H), SCREEN.to_pos2())
}

/// The one line a stage has: along its top and along its left edge, not round it.
fn stage_edge(stage: Rect) -> Vec<Rect> {
    vec![
        stage.with_max_y(stage.top() + LINE),
        stage.with_max_x(stage.left() + LINE),
    ]
}

#[test]
fn the_toolbar_the_rail_and_the_list_share_one_fill_and_the_stage_has_its_own() {
    for mode in [ThemePref::Dark, ThemePref::Light] {
        let mut st = shell_state();
        st.settings.theme = mode;
        let shapes = painted(&st, true);
        let p = theme::palette();
        let low = SCREEN.y - 3.0;
        for (name, at, fill) in [
            ("toolbar", pos2(400.0, 2.0), p.bg_panel),
            ("rail", pos2(6.0, low), p.bg_panel),
            ("list", pos2(size::RAIL_W + 6.0, low), p.bg_panel),
            ("stage", pos2(SCREEN.x - 4.0, low), p.bg_app),
        ] {
            assert_eq!(fill_at(&shapes, at), Some(fill), "{name}, {mode:?}");
        }
    }
}

#[test]
fn one_hairline_runs_along_the_top_and_left_edge_of_the_stage() {
    let open = shell_state();
    let mut playing = shell_state();
    playing.playback = Some(playback_of(&DeviceId::lan("cam-1")));
    // Playback opened from fullscreen brings the chrome back, and the line with it.
    let mut from_fullscreen = shell_state();
    from_fullscreen.playback = Some(playback_of(&DeviceId::lan("cam-1")));
    from_fullscreen.fullscreen = Some(0);
    for (name, st, list) in [
        ("list open", &open, true),
        ("list closed", &open, false),
        ("playback", &playing, true),
        ("playback from fullscreen", &from_fullscreen, true),
    ] {
        let left = size::RAIL_W + if list { size::LIST_W } else { 0.0 };
        let stage = stage(left);
        let shapes = painted(st, list);
        assert_eq!(seams(&shapes, stage), stage_edge(stage), "{name}");
        // On top of the stage's own fill, not hidden under it.
        let border = Some(theme::palette().border);
        for at in [vec2(0.5, 300.0), vec2(300.0, 0.5)] {
            assert_eq!(fill_at(&shapes, stage.min + at), border, "{name}, {at:?}");
        }
    }
}

#[test]
fn a_fullscreen_camera_has_no_hairline() {
    let shapes = painted(&fullscreen_state(), true);
    assert_eq!(seams(&shapes, Rect::NOTHING), Vec::<Rect>::new());
}

#[test]
fn the_hairline_is_a_whole_number_of_pixels_at_every_scale() {
    let chrome = Chrome::of(&shell_state(), true);
    for (scale, px) in [(1.0, 1.0), (1.25, 1.0), (1.5, 2.0), (2.0, 2.0)] {
        let mut input = egui::RawInput::default();
        input
            .viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .native_pixels_per_point = Some(scale);
        let mut out = egui::Context::default().run_ui(input, |ui| {
            chrome.paint_stage_edge(ui, stage(size::RAIL_W));
        });
        out.textures_delta.clear();
        let widths: Vec<f32> = out
            .shapes
            .iter()
            .filter_map(|c| match &c.shape {
                Shape::Rect(r) => Some((r.rect.size().min_elem() * scale * 100.0).round() / 100.0),
                _ => None,
            })
            .collect();
        assert_eq!(widths, [px, px], "scale {scale}");
    }
}
