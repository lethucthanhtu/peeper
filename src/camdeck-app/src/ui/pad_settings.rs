//! Settings section "Tay cầm / Gamepad" (ADR-0022): enable, detected pads, deadzone and PTZ
//! speed, invert Y, background input, press-to-bind, a live test view and reset. Every change
//! is a [`Msg::SetGamepadConfig`], which saves the config.

use eframe::egui;

use camdeck_config::model::GamepadConfig;

use super::theme::{self, space, text};
use crate::gamepad::controller::Live;
use crate::gamepad::mapping::{Action, Bindings};
use crate::gamepad::{PadAxis, PadButton, PadKind};
use crate::i18n::{self, Key};
use crate::state::{AppState, Msg};

/// What the section shows and asks for, copied to and from [`super::pad::PadUi`] each frame.
#[derive(Debug, Default)]
pub struct PadPanel {
    pub live: Live,
    pub capturing: Option<Action>,
    /// A press-to-bind to start (`Some(Some(a))`) or cancel (`Some(None)`).
    pub request: Option<Option<Action>>,
}

pub fn action_label(a: Action) -> &'static str {
    i18n::t(match a {
        Action::Fullscreen => Key::PadActFullscreen,
        Action::Back => Key::PadActBack,
        Action::Snapshot => Key::PadActSnapshot,
        Action::Audio => Key::PadActAudio,
        Action::More => Key::PadActMore,
        Action::Layout => Key::PadActLayout,
        Action::Prev => Key::PadActPrev,
        Action::Next => Key::PadActNext,
        Action::Up => Key::PadActUp,
        Action::Down => Key::PadActDown,
        Action::Left => Key::PadActLeft,
        Action::Right => Key::PadActRight,
        Action::Eco => Key::PadActEco,
    })
}

fn kind_label(k: PadKind) -> &'static str {
    i18n::t(match k {
        PadKind::Xbox => Key::PadKindXbox,
        PadKind::PlayStation => Key::PadKindPlayStation,
        PadKind::Generic => Key::PadKindGeneric,
    })
}

pub fn show(ui: &mut egui::Ui, state: &AppState, panel: &mut PadPanel) -> Vec<Msg> {
    let p = theme::palette();
    let saved = &state.settings.gamepad;
    let mut cfg = saved.clone();

    theme::settings_group(ui, |ui| {
        theme::toggle_row(ui, i18n::t(Key::PadEnable), None, &mut cfg.enabled);
        theme::settings_divider(ui);
        ui.add_space(space::XS);
        if panel.live.pads.is_empty() {
            ui.label(
                egui::RichText::new(i18n::t(Key::PadNone))
                    .font(theme::font(text::BODY_SM))
                    .color(p.text_muted),
            );
        } else {
            for pad in &panel.live.pads {
                ui.label(
                    egui::RichText::new(format!("{} · {}", pad.name, kind_label(pad.kind)))
                        .font(theme::font(text::BODY))
                        .color(p.text),
                );
            }
        }
        ui.add_space(space::XS);
        theme::settings_divider(ui);
        theme::toggle_row(ui, i18n::t(Key::PadInvertY), None, &mut cfg.invert_y);
        theme::settings_divider(ui);
        theme::toggle_row(ui, i18n::t(Key::PadBackground), None, &mut cfg.background);
    });

    ui.add_space(space::MD);
    theme::settings_group(ui, |ui| {
        theme::settings_row(ui, i18n::t(Key::PadDeadzone), None, |ui| {
            let r = ui.add(egui::Slider::new(&mut cfg.deadzone, 0.05..=0.5).fixed_decimals(2));
            theme::paint_focus_ring(ui, &r, theme::radius::SM);
        });
        theme::settings_divider(ui);
        theme::settings_row(ui, i18n::t(Key::PadSpeed), None, |ui| {
            let r = ui.add(egui::Slider::new(&mut cfg.ptz_speed, 0.1..=1.0).fixed_decimals(2));
            theme::paint_focus_ring(ui, &r, theme::radius::SM);
        });
    });

    ui.add_space(space::SM);
    let bindings = Bindings::from_config(&saved.bindings);
    let muted = |ui: &mut egui::Ui, s: &str| {
        ui.label(
            egui::RichText::new(s)
                .font(theme::font(text::CAPTION))
                .color(p.text_muted),
        )
    };
    muted(ui, i18n::t(Key::PadSticks));
    muted(
        ui,
        &i18n::pad_preset_hint(bindings.button(Action::Audio).glyph()),
    );

    ui.add_space(space::MD);
    theme::settings_group(ui, |ui| {
        ui.add_space(space::XS);
        egui::CollapsingHeader::new(i18n::t(Key::PadButtons))
            .id_salt("camdeck.settings.pad.buttons")
            .default_open(false)
            .show(ui, |ui| {
                muted(ui, i18n::t(Key::PadBindTip));
                ui.add_space(space::XS);
                egui::Grid::new("camdeck.settings.pad.binds")
                    .num_columns(2)
                    .spacing([space::LG, space::XS])
                    .show(ui, |ui| {
                        for a in Action::ALL {
                            ui.label(action_label(a));
                            let waiting = panel.capturing == Some(a);
                            let text = if waiting {
                                i18n::t(Key::PadPressButton)
                            } else {
                                bindings.button(a).glyph()
                            };
                            let r = ui.selectable_label(waiting, text);
                            theme::paint_focus_ring(ui, &r, theme::radius::SM);
                            if r.clicked() {
                                panel.request = Some((!waiting).then_some(a));
                            }
                            ui.end_row();
                        }
                    });
            });
        ui.add_space(space::XS);
        theme::settings_divider(ui);
        ui.add_space(space::XS);
        egui::CollapsingHeader::new(i18n::t(Key::PadTest))
            .id_salt("camdeck.settings.pad.test")
            .default_open(false)
            .show(ui, |ui| live_view(ui, &panel.live));
        ui.add_space(space::XS);
    });

    ui.add_space(space::MD);
    if theme::add_button(
        ui,
        theme::ButtonKind::Secondary,
        i18n::t(Key::PadReset),
        true,
    )
    .clicked()
    {
        cfg = GamepadConfig {
            enabled: cfg.enabled,
            ..GamepadConfig::default()
        };
    }
    if cfg != *saved {
        vec![Msg::SetGamepadConfig(cfg)]
    } else {
        Vec::new()
    }
}

/// Two stick dots, two trigger bars and the held buttons.
fn live_view(ui: &mut egui::Ui, live: &Live) {
    let p = theme::palette();
    let kind = live.pads.first().map_or(PadKind::Generic, |pad| pad.kind);
    ui.horizontal(|ui| {
        for (x, y) in [
            (PadAxis::LeftX, PadAxis::LeftY),
            (PadAxis::RightX, PadAxis::RightY),
        ] {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(56.0, 56.0), egui::Sense::hover());
            let painter = ui.painter_at(rect);
            let r = rect.width() / 2.0 - 4.0;
            painter.circle_stroke(rect.center(), r, egui::Stroke::new(1.0, p.border_strong));
            let at = rect.center() + egui::vec2(live.axes[x.index()], -live.axes[y.index()]) * r;
            painter.circle_filled(at, 4.0, p.accent);
        }
        for t in [PadAxis::LeftTrigger, PadAxis::RightTrigger] {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(10.0, 56.0), egui::Sense::hover());
            let painter = ui.painter_at(rect);
            painter.rect_stroke(
                rect,
                theme::radius::SM,
                egui::Stroke::new(1.0, p.border_strong),
                egui::StrokeKind::Inside,
            );
            let v = live.axes[t.index()].clamp(0.0, 1.0);
            let fill = egui::Rect::from_min_max(
                egui::pos2(rect.left(), rect.bottom() - rect.height() * v),
                rect.max,
            );
            painter.rect_filled(fill, theme::radius::SM, p.accent);
        }
    });
    let held: Vec<&str> = live
        .pressed
        .iter()
        .map(|b: &PadButton| b.glyph_for(kind))
        .collect();
    ui.label(if held.is_empty() {
        "–".to_owned()
    } else {
        held.join("  ")
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_action_has_its_own_label() {
        let labels: std::collections::BTreeSet<_> = Action::ALL.map(action_label).into();
        assert_eq!(labels.len(), Action::ALL.len());
    }
}
