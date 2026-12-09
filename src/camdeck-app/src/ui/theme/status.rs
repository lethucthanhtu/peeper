//! Status marks and notices: [`StatusTone`], [`status_dot`], [`status_chip`], [`error_notice`] and
//! [`error_alert`].
//!
//! Red is never the only signal (WCAG 1.4.1, UX-79): a failed status is a warning icon rather than
//! a dot, an error notice starts with the same icon, and [`danger_icon`] gives the danger buttons
//! theirs. Callers get all of it from these helpers.

use eframe::egui::{self, Atom, Color32, RichText, Stroke};

use super::{ERROR_NOTICE_MARGIN, STATUS_CHIP_MARGIN, font, palette, radius, space, text};
use crate::ui::icons::{self, Icon};

/// The line height inside a [`status_chip`].
const STATUS_CHIP_LINE: f32 = 16.0;

/// Side of the dot that marks a working, coming-up or idle state.
const DOT: f32 = 8.0;

/// Side of the warning icon that replaces the dot of a failed state.
const FAILED_ICON: f32 = 12.0;

/// Side of the warning icon in an error notice and on a danger button.
const ICON: f32 = 14.0;

/// An atom for a button that paints the warning icon in `color`, so the danger red of a
/// [`super::ButtonKind::Danger`] button is paired with a shape.
pub(super) fn danger_icon<'a>(color: Color32) -> Atom<'a> {
    Atom::paint(egui::vec2(ICON, ICON), move |ui, args| {
        icons::paint(ui.painter(), args.rect, Icon::Warning, color);
    })
}

/// How a state reads at a glance: the colour of a [`status_dot`] or [`status_chip`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusTone {
    /// Working: green.
    Good,
    /// Coming up or backing off: amber.
    Warn,
    /// Failed: red, drawn as a warning icon so it does not rely on colour.
    Bad,
    /// Off or not started: the `offline` grey.
    Idle,
}

impl StatusTone {
    /// The palette colour of the tone.
    pub fn color(self) -> Color32 {
        let p = palette();
        match self {
            Self::Good => p.online,
            Self::Warn => p.warning,
            Self::Bad => p.danger,
            Self::Idle => p.offline,
        }
    }
}

/// The mark of `tone`, laid out inline with text: a filled dot 8 px across, or for
/// [`StatusTone::Bad`] a 12 px warning icon in the danger red.
pub fn status_dot(ui: &mut egui::Ui, tone: StatusTone) -> egui::Response {
    let failed = tone == StatusTone::Bad;
    let side = if failed { FAILED_ICON } else { DOT };
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::hover());
    if failed {
        icons::paint(ui.painter(), rect, Icon::Warning, tone.color());
    } else {
        ui.painter()
            .circle_filled(rect.center(), DOT / 2.0, tone.color());
    }
    resp
}

/// A pill with a status dot and a short label (the state of a bridge, say).
pub fn status_chip(ui: &mut egui::Ui, tone: StatusTone, label: &str) -> egui::Response {
    let p = palette();
    egui::Frame::new()
        .fill(if tone == StatusTone::Bad {
            p.danger_bg
        } else {
            p.bg_input
        })
        .corner_radius(radius::PILL)
        .inner_margin(STATUS_CHIP_MARGIN)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = space::SM;
            // A 16 px line, not the 28 px control row, so the chip is 26 high.
            ui.spacing_mut().interact_size.y = STATUS_CHIP_LINE;
            ui.horizontal(|ui| {
                status_dot(ui, tone);
                ui.label(
                    RichText::new(label)
                        .font(font(text::CAPTION))
                        .color(p.text_muted),
                );
            });
        })
        .response
}

/// A red notice box with `message` wrapped inside, for a failure the user can read and act on. It
/// starts with a warning icon, so the failure is not told by the red alone.
pub fn error_notice(ui: &mut egui::Ui, message: &str) {
    error_notice_label(ui, message);
}

/// [`error_notice`] that a screen reader announces as soon as it appears: the message is an
/// assertive live region with the alert role. For an error that follows a user action (sign-in),
/// where nothing else tells a screen-reader user that the action failed.
pub fn error_alert(ui: &mut egui::Ui, message: &str) -> egui::Response {
    let label = error_notice_label(ui, message);
    ui.ctx().accesskit_node_builder(label.id, |node| {
        node.set_role(egui::accesskit::Role::Alert);
        node.set_live(egui::accesskit::Live::Assertive);
    });
    label
}

/// One line of danger-red text led by the warning icon, for an inline error under a field.
/// Returns the response of the text, so a caller can mark it as a live region.
pub fn danger_line(ui: &mut egui::Ui, message: &str, size: f32) -> egui::Response {
    let p = palette();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = space::XS;
        icons::glyph(ui, Icon::Warning, size.max(FAILED_ICON), p.danger);
        ui.label(RichText::new(message).size(size).color(p.danger))
    })
    .inner
}

/// Draws the notice box and returns the response of the message label inside it.
fn error_notice_label(ui: &mut egui::Ui, message: &str) -> egui::Response {
    let p = palette();
    egui::Frame::new()
        .fill(p.danger_bg)
        .stroke(Stroke::new(1.0, p.danger))
        .corner_radius(radius::CONTROL)
        .inner_margin(ERROR_NOTICE_MARGIN)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = space::SM;
                let line = ui.fonts_mut(|f| f.row_height(&font(text::BODY_SM)));
                // The icon is centred on the first line of the message.
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(ICON, line.max(ICON)), egui::Sense::hover());
                let icon = egui::Rect::from_center_size(rect.center(), egui::vec2(ICON, ICON));
                icons::paint(ui.painter(), icon, Icon::Warning, p.danger);
                ui.add(
                    egui::Label::new(
                        RichText::new(message)
                            .font(font(text::BODY_SM))
                            .color(p.text),
                    )
                    .wrap(),
                )
            })
            .inner
        })
        .inner
}

#[cfg(test)]
mod tests;
