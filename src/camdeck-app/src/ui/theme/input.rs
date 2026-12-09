//! Text-input chrome that egui's own style cannot scope to text fields: the resting edge and
//! the focus ring (UX-61).
//!
//! egui draws a `TextEdit` frame with `widgets.inactive.bg_stroke`, the same stroke every
//! button rests with, so a 3:1 edge set there would also outline every button. Its focused
//! frame uses `visuals.selection.stroke`, which is also the colour of selected text on
//! `selection.bg_fill`, so it has to stay `on_accent`, not an accent ring. Per-widget style
//! providers would fix both, but egui keeps them behind its `experimental` feature.
//!
//! [`InputChrome`] closes the gap at the end of every pass: it strokes each enabled text field
//! with [`edge`] and the focused one with the same 2 px accent ring [`super::paint_focus_ring`]
//! gives every other control, so no call site has to remember either.

use eframe::egui::{self, CornerRadius, Stroke, StrokeKind};

use super::{Palette, palette, radius};

/// The width of the focus ring, the same 2 px as [`super::paint_focus_ring`].
const RING_WIDTH: f32 = 2.0;

/// The resting edge of a text field: `border_strong` clears 3:1 against the input fill and
/// every surface in both themes, where `border` is 1.2:1 in dark.
pub(super) fn edge(p: &Palette) -> Stroke {
    Stroke::new(1.0, p.border_strong)
}

/// Paints the edge of every text field and the ring of the focused one.
pub(super) struct InputChrome;

impl InputChrome {
    /// Registers the chrome on `ctx`. Calling it again is a no-op: egui keeps one plugin per
    /// type.
    pub(super) fn install(ctx: &egui::Context) {
        ctx.add_plugin(Self);
    }
}

/// Whether `sense` could be an editable text field's: clickable and focusable. Read-only text
/// and plain labels only hover, so they are ruled out before the memory lookup. Drag is not
/// required: on a touch screen an unfocused field senses click only.
fn could_be_text_field(sense: egui::Sense) -> bool {
    sense.senses_click() && sense.is_focusable()
}

impl egui::Plugin for InputChrome {
    fn debug_name(&self) -> &'static str {
        "peeper text input chrome"
    }

    fn on_end_pass(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx();
        let focused = ctx.memory(|m| m.focused());
        // Not `Context::read_response`: building a `Response` there also makes a focused widget
        // surrender its focus when the pointer clicked elsewhere this pass, which would undo a
        // `request_focus` made after such a click.
        let candidates: Vec<egui::WidgetRect> = ctx.viewport(|v| {
            v.this_pass
                .widgets
                .layers()
                .flat_map(|(_, rects)| rects.iter())
                .filter(|w| w.enabled && could_be_text_field(w.sense))
                .copied()
                .collect()
        });
        let p = palette();
        let corner = CornerRadius::same(radius::CONTROL);
        for widget in candidates {
            // Only text fields keep a `TextEditState`.
            if egui::text_edit::TextEditState::load(ctx, widget.id).is_none() {
                continue;
            }
            // A field scrolled partly out of view is clipped to what is still visible.
            let visible = widget.interact_rect;
            if !visible.is_positive() {
                continue;
            }
            let stroke = if Some(widget.id) == focused {
                Stroke::new(RING_WIDTH, p.accent)
            } else {
                edge(p)
            };
            ctx.layer_painter(widget.layer_id)
                .with_clip_rect(visible)
                .rect_stroke(widget.rect, corner, stroke, StrokeKind::Inside);
        }
    }
}

#[cfg(test)]
mod tests;
