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
//!
//! egui records no widget type, and a `DragValue` keeps the `TextEditState` of its edit mode
//! after the edit ends, so two kinds of field claim their look for the pass instead:
//! [`drag_value`] marks a drag value that is not being edited as no text field, and
//! [`paints_own_edge`] marks a field that strokes its own state edge, such as a warning border,
//! so the chrome leaves its rest alone and rings it from outside when it is focused.

use eframe::egui::{self, CornerRadius, Stroke, StrokeKind};

use super::{Palette, palette, radius};

/// The width of the focus ring, the same 2 px as [`super::paint_focus_ring`].
const RING_WIDTH: f32 = 2.0;

/// The resting edge of a text field: `border_strong` clears 3:1 against the input fill and
/// every surface in both themes, where `border` is 1.2:1 in dark.
pub(super) fn edge(p: &Palette) -> Stroke {
    Stroke::new(1.0, p.border_strong)
}

/// What a widget told the chrome about itself this pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Claim {
    /// Not a text field this pass: no edge and no ring.
    NotATextField,
    /// Paints its own edge: no resting edge, and the focus ring goes outside it.
    OwnEdge,
}

/// Where this pass's claims live in the context's temporary data.
fn claims_id() -> egui::Id {
    egui::Id::unique("peeper-input-chrome-claims")
}

fn claim(ctx: &egui::Context, id: egui::Id, claim: Claim) {
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<egui::IdMap<Claim>>(claims_id())
            .insert(id, claim);
    });
}

/// Adds `value` to `ui`. While it is not being edited it is a drag button, not a text field,
/// so it gets no input edge even though it keeps the text state of its last edit.
pub(crate) fn drag_value(ui: &mut egui::Ui, value: egui::DragValue<'_>) -> egui::Response {
    let resp = ui.add(value);
    if !ui.memory(|m| m.has_focus(resp.id)) {
        claim(ui.ctx(), resp.id, Claim::NotATextField);
    }
    resp
}

/// Marks the field `id` as painting its own edge this pass, such as a warning border: the
/// chrome then draws no resting edge over it and puts the focus ring outside it.
pub(crate) fn paints_own_edge(ctx: &egui::Context, id: egui::Id) {
    claim(ctx, id, Claim::OwnEdge);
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

    fn on_begin_pass(&mut self, ui: &mut egui::Ui) {
        ui.ctx()
            .data_mut(|d| d.remove::<egui::IdMap<Claim>>(claims_id()));
    }

    fn on_end_pass(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx();
        let claims: egui::IdMap<Claim> = ctx.data(|d| d.get_temp(claims_id())).unwrap_or_default();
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
            let is_focused = Some(widget.id) == focused;
            let (stroke, kind, clip) = match (claims.get(&widget.id), is_focused) {
                (Some(Claim::NotATextField), _) | (Some(Claim::OwnEdge), false) => continue,
                // Outside the field's own edge, so a warning colour stays visible.
                (Some(Claim::OwnEdge), true) => (
                    Stroke::new(RING_WIDTH, p.accent),
                    StrokeKind::Outside,
                    visible.expand(RING_WIDTH),
                ),
                (None, true) => (
                    Stroke::new(RING_WIDTH, p.accent),
                    StrokeKind::Inside,
                    visible,
                ),
                (None, false) => (edge(p), StrokeKind::Inside, visible),
            };
            ctx.layer_painter(widget.layer_id)
                .with_clip_rect(clip)
                .rect_stroke(widget.rect, corner, stroke, kind);
        }
    }
}

#[cfg(test)]
mod tests;
