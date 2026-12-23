//! The icon before Undo in the toast: an arrow that turns back to the left (mockup `.toast`).

use std::f32::consts::PI;

use eframe::egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, pos2, vec2};

/// The side of the box the icon is described in.
const BOX: f32 = 16.0;
/// Width of its lines in that box.
const LINE: f32 = 1.5;
/// Parts of the half turn, enough to look round at this size.
const STEPS: usize = 12;

/// Paints the icon to fill `rect`, in the colour `ink`.
pub(super) fn paint(painter: &Painter, rect: Rect, ink: Color32) {
    let scale = rect.width() / BOX;
    let at = |p: Pos2| rect.min + p.to_vec2() * scale;
    let stroke = Stroke::new(LINE * scale, ink);
    let (centre, radius) = (pos2(10.0, 9.5), 3.5);
    let turn = (0..=STEPS).map(|i| {
        let angle = PI * i as f32 / STEPS as f32;
        centre + vec2(angle.sin(), -angle.cos()) * radius
    });
    let shaft = std::iter::once(pos2(3.0, 6.0))
        .chain(turn)
        .chain([pos2(6.0, 13.0)]);
    painter.add(Shape::line(shaft.map(at).collect(), stroke));
    let head = [pos2(5.5, 3.5), pos2(3.0, 6.0), pos2(5.5, 8.5)];
    painter.add(Shape::line(head.map(at).to_vec(), stroke));
}
