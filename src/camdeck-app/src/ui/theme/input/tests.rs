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
