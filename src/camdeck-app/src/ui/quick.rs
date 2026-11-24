//! UI: the quick controls row in a tile's More menu (privacy, tracking, light, flip, siren).
//!
//! One icon toggle per control the camera offers, with a short label under it and the
//! longer text as tooltip. The siren asks for a confirm before it sounds.

use eframe::egui;

use camdeck_core::caps::QuickControl;
use camdeck_core::ids::DeviceId;

use super::icons::{self, Icon};
use super::theme::{self, space, text};
use crate::i18n;
use crate::quick::{QuickMsg, QuickState};
use crate::state::{AppState, Msg};

fn icon(c: QuickControl) -> Icon {
    match c {
        QuickControl::Privacy => Icon::EyeOff,
        QuickControl::Tracking => Icon::Tracking,
        QuickControl::AlarmLight => Icon::Bulb,
        QuickControl::ImageFlip => Icon::Flip,
        QuickControl::Siren => Icon::Siren,
    }
}

/// What a click on control `c` asks for: the opposite of what it shows now.
pub fn toggle(q: &QuickState, id: &DeviceId, c: QuickControl) -> Msg {
    let on = q.get(id, c).unwrap_or(false);
    Msg::Quick(QuickMsg::Set(id.clone(), c, !on))
}

/// Draws the row for `offered` and, while it waits, the siren confirm.
pub fn show(
    ui: &mut egui::Ui,
    state: &AppState,
    id: &DeviceId,
    offered: &[QuickControl],
) -> Vec<Msg> {
    let mut out = Vec::new();
    let p = theme::palette();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = space::XS;
        for &c in offered {
            let (label, tip) = i18n::quick_control(c);
            let on = state.quick.get(id, c) == Some(true);
            ui.vertical_centered(|ui| {
                ui.set_width(52.0);
                if icons::button(ui, icon(c), tip, true, on).clicked() {
                    out.push(toggle(&state.quick, id, c));
                }
                ui.label(
                    egui::RichText::new(label)
                        .size(text::CAPTION)
                        .color(p.text_muted),
                );
            });
        }
    });
    if state.quick.confirm_siren.as_ref() == Some(id) {
        ui.separator();
        ui.label(egui::RichText::new(i18n::siren_confirm()).color(p.text));
        ui.horizontal(|ui| {
            let kind = theme::ButtonKind::Danger;
            if theme::add_kind(ui, kind, theme::button(kind, i18n::siren_start()), true).clicked() {
                out.push(Msg::Quick(QuickMsg::ConfirmSiren));
            }
            let kind = theme::ButtonKind::Secondary;
            if theme::add_kind(ui, kind, theme::button(kind, i18n::cancel()), true).clicked() {
                out.push(Msg::Quick(QuickMsg::CancelSiren));
            }
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_click_asks_for_the_opposite_of_what_shows() {
        let a = DeviceId::lan("a");
        let mut q = QuickState::default();
        let set = |q: &QuickState| match toggle(q, &a, QuickControl::Tracking) {
            Msg::Quick(QuickMsg::Set(id, QuickControl::Tracking, on)) if id == a => on,
            m => panic!("{m:?}"),
        };
        assert!(set(&q), "unknown state turns on");
        q.update(QuickMsg::Read(
            a.clone(),
            QuickControl::Tracking,
            Some(true),
        ));
        assert!(!set(&q));
    }
}
