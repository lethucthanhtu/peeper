//! The dialog footer button bar: [`dialog_actions`], [`dialog_actions_with_focus`] and
//! [`dialog_action_responses`], which lays the buttons out and hands back every response.

use eframe::egui;

use super::{
    ButtonKind, DIALOG_ACTION_RING, DialogAction, add_kind, button, dialog_button_order, focus_if,
    font_semibold, paint_focus_ring, palette, shown_kind, size, space, text,
};

fn action_width(ui: &egui::Ui, label: &str) -> f32 {
    let font = font_semibold(text::BODY);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, palette().text);
    let pad_x = ui.spacing().button_padding.x * 2.0;
    (galley.size().x + pad_x + 2.0).max(size::DIALOG_BUTTON_MIN_W)
}

/// Renders a right-aligned dialog button bar with consistent size, spacing and order
/// (primary on the right), creating widgets left-to-right so Tab order matches visual order.
/// Returns the index in `actions` of the button clicked this frame, if any.
pub fn dialog_actions(ui: &mut egui::Ui, actions: &[DialogAction<'_>]) -> Option<usize> {
    dialog_actions_with_focus(ui, actions, false)
}

/// Like [`dialog_actions`], optionally requesting keyboard focus on the first enabled primary
/// button.
pub fn dialog_actions_with_focus(
    ui: &mut egui::Ui,
    actions: &[DialogAction<'_>],
    focus_primary: bool,
) -> Option<usize> {
    let focus = actions
        .iter()
        .position(|a| a.kind == ButtonKind::Primary && a.enabled)
        .filter(|_| focus_primary);
    let responses = dialog_action_responses(ui, actions, focus);
    responses.iter().position(egui::Response::clicked)
}

/// Lays out the same bar as [`dialog_actions`] and returns one response per action, in the
/// order of `actions` (not the on-screen order), so a caller can describe a button. `focus` is
/// the index in `actions` to request keyboard focus on; the request is made before the focus
/// ring is painted, so the ring shows in the same frame.
pub fn dialog_action_responses(
    ui: &mut egui::Ui,
    actions: &[DialogAction<'_>],
    focus: Option<usize>,
) -> Vec<egui::Response> {
    if actions.is_empty() {
        return Vec::new();
    }
    let kinds: Vec<ButtonKind> = actions.iter().map(|a| a.kind).collect();
    let order = dialog_button_order(&kinds);
    let gap = space::SM;
    let total_w: f32 = order
        .iter()
        .map(|&i| action_width(ui, actions[i].label))
        .sum::<f32>()
        + gap * (order.len().saturating_sub(1) as f32);

    let mut responses: Vec<Option<egui::Response>> = vec![None; actions.len()];
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        let lead = (ui.available_width() - total_w).max(0.0);
        if lead > 0.0 {
            ui.add_space(lead);
        }
        for &idx in &order {
            let act = &actions[idx];
            let kind = shown_kind(act.kind, act.enabled);
            let btn = button(kind, act.label)
                .min_size(egui::vec2(size::DIALOG_BUTTON_MIN_W, size::DIALOG_BUTTON_H));
            let mut resp = add_kind(ui, kind, btn, act.enabled);
            if let Some(tip) = act.disabled_tip {
                resp = resp.on_disabled_hover_text(tip);
            }
            focus_if(ui, &resp, focus == Some(idx));
            paint_focus_ring(ui, &resp, DIALOG_ACTION_RING);
            responses[idx] = Some(resp);
        }
    });
    responses.into_iter().flatten().collect()
}

#[cfg(test)]
mod tests;
