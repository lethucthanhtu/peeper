//! Keyboard helpers for the sketch map: arrow-key deltas, one-shot key presses and the focus
//! lock that keeps arrow keys on the focused marker.

use eframe::egui::{self, Modifiers};

/// World-unit step for keyboard arrow movement and resizing.
pub(super) const KEY_STEP: f32 = 25.0;
/// Fine world-unit step for `Shift + Arrow` camera nudging.
pub(super) const KEY_STEP_FINE: f32 = 10.0;
/// Coarse world-unit step for `Ctrl + Arrow` camera jumping across areas.
pub(super) const KEY_STEP_COARSE: f32 = 75.0;

pub(super) fn consume_arrow_delta(ctx: &egui::Context) -> Option<(f32, f32, bool, bool)> {
    ctx.input_mut(|i| {
        let shift = i.modifiers.shift;
        let ctrl = i.modifiers.ctrl || i.modifiers.command;
        let mut dx = 0.0_f32;
        let mut dy = 0.0_f32;
        if i.consume_key(i.modifiers, egui::Key::ArrowLeft) {
            dx -= 1.0;
        }
        if i.consume_key(i.modifiers, egui::Key::ArrowRight) {
            dx += 1.0;
        }
        if i.consume_key(i.modifiers, egui::Key::ArrowUp) {
            dy -= 1.0;
        }
        if i.consume_key(i.modifiers, egui::Key::ArrowDown) {
            dy += 1.0;
        }
        (dx != 0.0 || dy != 0.0).then_some((dx, dy, shift, ctrl))
    })
}

pub(super) fn consume_key(ctx: &egui::Context, key: egui::Key) -> bool {
    ctx.input_mut(|i| i.consume_key(Modifiers::NONE, key))
}

pub(super) fn lock_arrows(ui: &egui::Ui, id: egui::Id) {
    ui.memory_mut(|m| {
        m.set_focus_lock_filter(
            id,
            egui::EventFilter {
                horizontal_arrows: true,
                vertical_arrows: true,
                ..Default::default()
            },
        );
    });
}
