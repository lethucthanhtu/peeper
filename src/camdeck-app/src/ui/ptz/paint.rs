//! Small painting helpers of the PTZ overlay.

use eframe::egui::{self, Rect, Stroke, Vec2};

use crate::ui::theme;

/// Fading ring and crosshair painted where the user clicked in tap-to-point mode.
pub(super) fn paint_point_marker(painter: &egui::Painter, at: egui::Pos2, alpha: f32) {
    let c = theme::dark().accent.gamma_multiply(alpha);
    let r = 8.0 + (1.0 - alpha) * 14.0;
    let stroke = Stroke::new(2.0, c);
    painter.circle_stroke(at, r, stroke);
    painter.circle_filled(at, 2.5, c);
    let arm = 5.0;
    let gap = 4.0;
    painter.line_segment(
        [at - egui::vec2(gap + arm, 0.0), at - egui::vec2(gap, 0.0)],
        stroke,
    );
    painter.line_segment(
        [at + egui::vec2(gap, 0.0), at + egui::vec2(gap + arm, 0.0)],
        stroke,
    );
    painter.line_segment(
        [at - egui::vec2(0.0, gap + arm), at - egui::vec2(0.0, gap)],
        stroke,
    );
    painter.line_segment(
        [at + egui::vec2(0.0, gap), at + egui::vec2(0.0, gap + arm)],
        stroke,
    );
}

/// Center-crops `tex_size` to cover `target_size` without stretching.
pub(super) fn thumb_uv_cover(tex_size: Vec2, target_size: Vec2) -> Rect {
    if tex_size.x <= 0.0 || tex_size.y <= 0.0 || target_size.x <= 0.0 || target_size.y <= 0.0 {
        return Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
    }
    let tex_aspect = tex_size.x / tex_size.y;
    let dst_aspect = target_size.x / target_size.y;
    if tex_aspect > dst_aspect {
        let keep = (dst_aspect / tex_aspect).clamp(0.0, 1.0);
        let pad = 0.5 * (1.0 - keep);
        Rect::from_min_max(egui::pos2(pad, 0.0), egui::pos2(1.0 - pad, 1.0))
    } else {
        let keep = (tex_aspect / dst_aspect).clamp(0.0, 1.0);
        let pad = 0.5 * (1.0 - keep);
        Rect::from_min_max(egui::pos2(0.0, pad), egui::pos2(1.0, 1.0 - pad))
    }
}
