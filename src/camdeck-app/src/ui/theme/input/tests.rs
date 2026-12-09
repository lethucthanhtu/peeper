//! Tests of the text-input boundary and focus ring: UX-61.

use eframe::egui::{self, Color32, Shape};

use super::edge;
use crate::ui::theme::{self, DARK, LIGHT, ThemeMode, apply_palette, contrast, install};

const BOUNDARY: f32 = 3.0;

fn both() -> [(ThemeMode, theme::Palette); 2] {
    [(ThemeMode::Dark, DARK), (ThemeMode::Light, LIGHT)]
}

/// Runs one 400 x 200 frame in `ctx` that shows a single-line text edit with a fixed id and
/// returns every shape it painted.
fn frame(ctx: &egui::Context, focus: bool) -> Vec<Shape> {
    let mut text = String::from("hello");
    let mut out = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(400.0, 200.0),
            )),
            ..Default::default()
        },
        |ui| {
            let id = egui::Id::unique("input-under-test");
            if focus {
                ui.memory_mut(|m| m.request_focus(id));
            }
            ui.add(egui::TextEdit::singleline(&mut text).id(id));
        },
    );
    out.textures_delta.clear();
    out.shapes.into_iter().map(|c| c.shape).collect()
}

fn ctx_in(mode: ThemeMode) -> egui::Context {
    let ctx = egui::Context::default();
    crate::i18n::install_fonts(&ctx);
    install(&ctx);
    theme::set_mode(mode);
    ctx
}

/// Whether `shapes` hold a 2 px stroked rectangle in the accent colour: the focus ring.
fn has_ring(shapes: &[Shape]) -> bool {
    let accent = theme::palette().accent;
    shapes.iter().any(|s| {
        matches!(s, Shape::Rect(r)
            if r.stroke.width >= 2.0 && r.stroke.color == accent)
    })
}

#[test]
fn the_input_boundary_clears_3_to_1_on_every_surface_it_sits_on() {
    for (mode, p) in both() {
        let edge = edge(&p);
        assert!(edge.width >= 1.0, "{mode:?}: the boundary is drawn");
        let surfaces: [(&str, Color32); 4] = [
            ("input", p.bg_input),
            ("app", p.bg_app),
            ("panel", p.bg_panel),
            ("raised", p.bg_raised),
        ];
        for (name, surface) in surfaces {
            let ratio = contrast(edge.color, surface);
            assert!(
                ratio >= BOUNDARY,
                "{mode:?}: input boundary on {name} is {ratio:.2}:1"
            );
        }
    }
}

#[test]
fn a_focused_text_edit_paints_the_2_px_accent_ring() {
    for (mode, _) in both() {
        let ctx = ctx_in(mode);
        frame(&ctx, true);
        let shapes = frame(&ctx, false);
        assert!(has_ring(&shapes), "{mode:?}: the focused input has a ring");
    }
}

#[test]
fn a_text_edit_without_focus_paints_no_ring() {
    for (mode, _) in both() {
        let ctx = ctx_in(mode);
        frame(&ctx, false);
        let shapes = frame(&ctx, false);
        assert!(
            !has_ring(&shapes),
            "{mode:?}: the resting input has no ring"
        );
    }
}

/// Whether `shapes` hold a 1 px stroked rectangle in `border_strong`: the resting input edge.
fn has_edge(shapes: &[Shape]) -> bool {
    let strong = theme::palette().border_strong;
    shapes.iter().any(|s| {
        matches!(s, Shape::Rect(r)
            if (r.stroke.width - 1.0).abs() < f32::EPSILON && r.stroke.color == strong)
    })
}

#[test]
fn a_resting_text_edit_paints_the_3_to_1_edge() {
    for (mode, _) in both() {
        let ctx = ctx_in(mode);
        frame(&ctx, false);
        let shapes = frame(&ctx, false);
        assert!(
            has_edge(&shapes),
            "{mode:?}: the resting input has its edge"
        );
    }
}

#[test]
fn buttons_keep_their_own_resting_look() {
    for (mode, p) in both() {
        let mut style = egui::Style::default();
        apply_palette(&mut style, mode);
        let rest = style.visuals.widgets.inactive.bg_stroke;
        assert_ne!(
            rest.color, p.border_strong,
            "{mode:?}: the input edge does not leak into the button style"
        );

        let ctx = ctx_in(mode);
        let button_frame = || {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(400.0, 200.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    let _ = ui.button("Save");
                },
            );
            out.textures_delta.clear();
            out.shapes.into_iter().map(|c| c.shape).collect::<Vec<_>>()
        };
        button_frame();
        let shapes = button_frame();
        assert!(!has_edge(&shapes), "{mode:?}: a button gets no input edge");
        assert!(!has_ring(&shapes), "{mode:?}: a resting button has no ring");
    }
}

/// Runs one 400 x 200 frame in `ctx` that draws `add_ui` and returns every shape it painted.
fn frame_with(ctx: &egui::Context, add_ui: impl FnMut(&mut egui::Ui)) -> Vec<Shape> {
    let mut out = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(400.0, 200.0),
            )),
            ..Default::default()
        },
        add_ui,
    );
    out.textures_delta.clear();
    out.shapes.into_iter().map(|c| c.shape).collect()
}

/// Draws a drag value, through [`super::drag_value`] when `helper`, and returns its id.
fn drag_frame(ctx: &egui::Context, helper: bool, value: &mut u8) -> (egui::Id, Vec<Shape>) {
    let mut id = egui::Id::NULL;
    let shapes = frame_with(ctx, |ui| {
        let dv = egui::DragValue::new(value).range(0..=59);
        id = if helper {
            super::drag_value(ui, dv).id
        } else {
            ui.add(dv).id
        };
    });
    (id, shapes)
}

/// Edits the drag value once (focus, two frames in edit mode), then lets go of it and returns
/// the shapes of the next two resting frames.
fn drag_value_after_one_edit(ctx: &egui::Context, helper: bool) -> Vec<Shape> {
    let mut value = 5;
    let (id, _) = drag_frame(ctx, helper, &mut value);
    ctx.memory_mut(|m| m.request_focus(id));
    let (_, editing) = drag_frame(ctx, helper, &mut value);
    assert!(has_ring(&editing), "a drag value being edited has the ring");
    drag_frame(ctx, helper, &mut value);
    assert!(
        egui::text_edit::TextEditState::load(ctx, id).is_some(),
        "the drag value keeps its edit state, which is what the chrome must not trust"
    );
    ctx.memory_mut(|m| m.surrender_focus(id));
    drag_frame(ctx, helper, &mut value);
    drag_frame(ctx, helper, &mut value).1
}

#[test]
fn a_resting_drag_value_gets_no_input_edge_after_an_edit() {
    for (mode, _) in both() {
        let shapes = drag_value_after_one_edit(&ctx_in(mode), true);
        assert!(
            !has_edge(&shapes),
            "{mode:?}: a resting drag value has no edge"
        );
        assert!(
            !has_ring(&shapes),
            "{mode:?}: a resting drag value has no ring"
        );
    }
}

#[test]
fn a_drag_value_added_without_the_helper_would_gain_the_edge() {
    // Why the helper exists: egui alone cannot tell a resting drag value from a text field.
    let shapes = drag_value_after_one_edit(&ctx_in(ThemeMode::Dark), false);
    assert!(has_edge(&shapes));
}

/// Draws a text edit with a fixed id that paints its own 2 px danger border like an invalid
/// field, and returns the field's rect with every shape painted.
fn warned_frame(ctx: &egui::Context, focus: bool) -> (egui::Rect, Vec<Shape>) {
    let mut text = String::from("25:99");
    let mut rect = egui::Rect::NOTHING;
    let shapes = frame_with(ctx, |ui| {
        let id = egui::Id::unique("warned-input-under-test");
        if focus {
            ui.memory_mut(|m| m.request_focus(id));
        }
        let resp = ui.add(egui::TextEdit::singleline(&mut text).id(id));
        ui.painter().rect_stroke(
            resp.rect,
            egui::CornerRadius::same(theme::radius::CONTROL),
            egui::Stroke::new(2.0, theme::palette().danger),
            egui::StrokeKind::Inside,
        );
        super::paints_own_edge(ui.ctx(), resp.id);
        rect = resp.rect;
    });
    (rect, shapes)
}

/// The strokes painted on `rect` in order, with their kind.
fn strokes_on(shapes: &[Shape], rect: egui::Rect) -> Vec<(egui::Stroke, egui::StrokeKind)> {
    shapes
        .iter()
        .filter_map(|s| match s {
            Shape::Rect(r) if r.rect == rect && r.stroke.width > 0.0 => {
                Some((r.stroke, r.stroke_kind))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn a_focused_field_keeps_its_warning_border_and_rings_outside_it() {
    for (mode, p) in both() {
        let ctx = ctx_in(mode);
        warned_frame(&ctx, true);
        let (rect, shapes) = warned_frame(&ctx, false);
        let strokes = strokes_on(&shapes, rect);
        let danger = strokes
            .iter()
            .position(|(s, _)| *s == egui::Stroke::new(2.0, p.danger));
        let Some(danger) = danger else {
            panic!("{mode:?}: the warning border is painted: {strokes:?}");
        };
        assert!(
            strokes[danger..]
                .iter()
                .all(|(s, k)| s.color == p.danger || *k == egui::StrokeKind::Outside),
            "{mode:?}: nothing after the warning paints inside over it: {strokes:?}"
        );
        assert!(
            strokes.contains(&(egui::Stroke::new(2.0, p.accent), egui::StrokeKind::Outside)),
            "{mode:?}: the focus ring sits outside the warning: {strokes:?}"
        );
    }
}

#[test]
fn a_resting_field_with_its_own_edge_gets_no_input_edge() {
    for (mode, _) in both() {
        let ctx = ctx_in(mode);
        warned_frame(&ctx, false);
        let (_, shapes) = warned_frame(&ctx, false);
        assert!(
            !has_edge(&shapes),
            "{mode:?}: the warning replaces the edge"
        );
        assert!(!has_ring(&shapes), "{mode:?}: no ring without focus");
    }
}
