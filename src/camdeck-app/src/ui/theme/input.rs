//! Text-input chrome that egui's own style cannot express: the focus ring.
//!
//! egui draws a focused `TextEdit` with `visuals.selection.stroke`, one pixel wide. That colour
//! is also the text colour of selected text on `selection.bg_fill`, so it has to stay
//! `on_accent`, not an accent ring. [`FocusRing`] closes the gap: at the end of every pass it
//! strokes the focused text field with the same 2 px accent ring [`super::paint_focus_ring`]
//! gives every other control, so no call site has to remember it.
//!
//! The resting boundary is plain style: `widgets.inactive.bg_stroke` in `apply_palette`.

use eframe::egui::{self, CornerRadius, Stroke, StrokeKind};

use super::{palette, radius};

/// The width of the focus ring, the same 2 px as [`super::paint_focus_ring`].
const RING_WIDTH: f32 = 2.0;

/// Strokes the text field that holds keyboard focus with the accent ring.
pub(super) struct FocusRing;

impl FocusRing {
    /// Registers the ring on `ctx`. Calling it again is a no-op: egui keeps one plugin per type.
    pub(super) fn install(ctx: &egui::Context) {
        ctx.add_plugin(Self);
    }
}

impl egui::Plugin for FocusRing {
    fn debug_name(&self) -> &'static str {
        "peeper text input focus ring"
    }

    fn on_end_pass(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx();
        let Some(id) = ctx.memory(|m| m.focused()) else {
            return;
        };
        // Only text fields keep a `TextEditState`; buttons and the like paint their own ring.
        if egui::text_edit::TextEditState::load(ctx, id).is_none() {
            return;
        }
        // Not `Context::read_response`: building a `Response` there also makes a focused widget
        // surrender its focus when the pointer clicked elsewhere this pass, which would undo a
        // `request_focus` made after such a click.
        let Some(widget) = ctx.viewport(|v| {
            let widgets = &v.this_pass.widgets;
            widgets
                .get(id)
                .or_else(|| v.prev_pass.widgets.get(id))
                .copied()
        }) else {
            return;
        };
        ctx.layer_painter(widget.layer_id).rect_stroke(
            widget.rect,
            CornerRadius::same(radius::CONTROL),
            Stroke::new(RING_WIDTH, palette().accent),
            StrokeKind::Inside,
        );
    }
}

#[cfg(test)]
mod tests;
