//! The Undo toast after a correction: what was set, and Undo (or Ctrl+Z), which sends the value
//! from before back. It stays 10 s of idle time, paused while hovered or focused, and a screen
//! reader hears it politely.

use camdeck_sitemap::CameraKey;
use camdeck_sitemap::model::Mount;
use eframe::egui::{self, Key, Modifiers, Rect, accesskit};

use crate::i18n::map::map2d_edit as say;
use crate::ui::theme::{self, ButtonKind, radius, size, space, text};

/// Idle time before the toast goes, seconds.
pub(crate) const STAY_S: f64 = 10.0;
/// Space between the toast and the bottom of the canvas, pixels (mockup `.toast`).
const ABOVE_PX: f32 = 56.0;

/// One correction that can still be undone.
#[derive(Debug)]
pub(crate) struct Toast {
    camera: CameraKey,
    set: Mount,
    previous: Mount,
    /// Idle seconds counted so far.
    idle: f64,
    /// The clock of the last frame it was drawn in.
    last: Option<f64>,
    /// Whether it was hovered or focused in that frame: the time since then is not idle.
    held: bool,
}

impl Toast {
    /// A toast for `camera`, just `set`, `previous` before.
    pub(crate) fn new(camera: CameraKey, set: Mount, previous: Mount) -> Self {
        Self {
            camera,
            set,
            previous,
            idle: 0.0,
            last: None,
            held: false,
        }
    }

    /// The camera the toast is about.
    pub(crate) fn camera(&self) -> &CameraKey {
        &self.camera
    }

    /// Draws the toast centred near the bottom of `canvas`. Gives back the value to send back on
    /// Undo, and whether the toast is done (undone or timed out).
    pub(crate) fn show(
        &mut self,
        ui: &egui::Ui,
        canvas: Rect,
        name: &str,
    ) -> (Option<(CameraKey, Mount)>, bool) {
        let now = ui.input(|i| i.time);
        let dt = self.last.map_or(0.0, |t| (now - t).max(0.0));
        self.last = Some(now);
        let words = say::corrected(name, self.set == Mount::Indoor);
        let (undo, held) = draw(ui, canvas, &words);
        let ctrl_z = !ui.ctx().text_edit_focused()
            && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Z));
        if undo || ctrl_z {
            return (Some((self.camera.clone(), self.previous.clone())), true);
        }
        if !self.held {
            self.idle += dt;
        }
        self.held = held;
        if self.idle >= STAY_S {
            return (None, true);
        }
        let left = if held { STAY_S } else { STAY_S - self.idle };
        ui.ctx().request_repaint_after_secs(left as f32);
        (None, false)
    }
}

/// The toast's surface, words and Undo. Gives back whether Undo was clicked and whether the toast
/// is hovered or focused.
fn draw(ui: &egui::Ui, canvas: Rect, words: &str) -> (bool, bool) {
    let p = theme::palette();
    let at = canvas.center_bottom() - egui::vec2(0.0, ABOVE_PX);
    let frame = egui::Frame::new()
        .fill(theme::toast_surface())
        .stroke(egui::Stroke::new(1.0, p.border))
        .corner_radius(radius::TOAST)
        .shadow(theme::toast_shadow())
        .inner_margin(egui::Margin {
            left: space::S14 as i8,
            right: space::S6 as i8,
            top: space::XS as i8,
            bottom: space::XS as i8,
        });
    let mut undo = false;
    let mut button_focused = false;
    let shown = egui::Area::new(egui::Id::unique(("map2d", "toast", "undo")))
        .order(egui::Order::Foreground)
        .pivot(egui::Align2::CENTER_BOTTOM)
        .fixed_pos(at)
        .show(ui.ctx(), |ui| {
            frame.show(ui, |ui| {
                ui.set_min_height(size::TOAST_MIN_H - 2.0 * space::XS);
                ui.spacing_mut().item_spacing.x = space::MD;
                ui.horizontal_centered(|ui| {
                    let line = egui::RichText::new(words)
                        .font(theme::font(text::BODY_SM))
                        .color(p.text);
                    ui.add(egui::Label::new(line).extend());
                    let button = theme::add_button(ui, ButtonKind::Ghost, say::undo(), true);
                    undo = button.clicked();
                    button_focused = button.has_focus();
                });
            });
        });
    let rect = shown.response.rect;
    let region = ui.interact(
        rect,
        egui::Id::unique(("map2d", "toast", "region")),
        egui::Sense::hover(),
    );
    ui.ctx().accesskit_node_builder(region.id, |node| {
        node.set_role(accesskit::Role::Status);
        node.set_label(words.to_owned());
        node.set_live(accesskit::Live::Polite);
    });
    let hovered = ui
        .ctx()
        .pointer_hover_pos()
        .is_some_and(|p| rect.contains(p));
    (undo, hovered || button_focused)
}
