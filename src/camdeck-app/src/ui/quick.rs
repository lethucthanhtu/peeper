//! UI: the quick controls row, compact Detection group, and Night vision segmented control
//! inside a tile's More menu.
//!
//! Brand-agnostic: renders only the controls and settings flagged by the camera's
//! capabilities. Every colour comes from `ui/theme.rs` and every label from `i18n`.

use eframe::egui::{self, CornerRadius, RichText, Stroke};

use camdeck_core::caps::{
    CameraSettingKey, CameraSettingValue, NightVisionMode, QuickControl, SENSITIVITY_MAX,
    SENSITIVITY_MIN,
};
use camdeck_core::ids::DeviceId;

use super::audio::OfferedSettings;
use super::icons::{self, Icon};
use super::theme::{self, radius, space, text};
use crate::cam_settings::CamSettingsMsg;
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
        QuickControl::StatusLed => Icon::Led,
    }
}

/// What a click on control `c` asks for: the opposite of what it shows now.
pub fn toggle(q: &QuickState, id: &DeviceId, c: QuickControl) -> Msg {
    let on = q.get(id, c).unwrap_or(false);
    Msg::Quick(QuickMsg::Set(id.clone(), c, !on))
}

/// Draws the quick-controls icon row and, while waiting, the siren confirm.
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
                ui.label(RichText::new(label).size(text::CAPTION).color(p.text_muted));
            });
        }
    });
    if state.quick.confirm_siren.as_ref() == Some(id) {
        ui.separator();
        ui.label(RichText::new(i18n::siren_confirm()).color(p.text));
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

/// Draws the compact Detection (1–6 sensitivity stepper + human/vehicle chips), Night
/// vision (segmented mode control), and Defence mode groups.
pub fn show_settings(
    ui: &mut egui::Ui,
    state: &AppState,
    id: &DeviceId,
    offered: &OfferedSettings,
) -> Vec<Msg> {
    let mut out = Vec::new();
    let p = theme::palette();

    if offered.sensitivity || offered.human || offered.vehicle {
        ui.label(
            RichText::new(i18n::detection_group())
                .size(text::CAPTION)
                .color(p.text_muted)
                .strong(),
        );
        if offered.sensitivity {
            let cur = state.cam_settings.sensitivity(id);
            let busy = state
                .cam_settings
                .busy(id, CameraSettingKey::DetectionSensitivity);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = space::SM;
                ui.label(
                    RichText::new(i18n::detection_sensitivity())
                        .size(text::BODY)
                        .color(p.text),
                );
                let val = cur.unwrap_or(3);
                let can_dec = !busy && cur.is_some_and(|v| v > SENSITIVITY_MIN);
                let can_inc = !busy && cur.is_some_and(|v| v < SENSITIVITY_MAX);
                if icons::button_sized(ui, Icon::Minus, "−", can_dec, false, 24.0).clicked() {
                    out.push(Msg::CamSettings(CamSettingsMsg::Set(
                        id.clone(),
                        CameraSettingKey::DetectionSensitivity,
                        CameraSettingValue::Sensitivity(val.saturating_sub(1)),
                    )));
                }
                let text_val = cur.map_or_else(|| "–".to_string(), |v| format!("{v}/6"));
                ui.add_sized(
                    egui::vec2(30.0, 22.0),
                    egui::Label::new(
                        RichText::new(text_val)
                            .size(text::BODY)
                            .color(p.text)
                            .strong(),
                    ),
                );
                if icons::button_sized(ui, Icon::Plus, "+", can_inc, false, 24.0).clicked() {
                    out.push(Msg::CamSettings(CamSettingsMsg::Set(
                        id.clone(),
                        CameraSettingKey::DetectionSensitivity,
                        CameraSettingValue::Sensitivity((val + 1).min(SENSITIVITY_MAX)),
                    )));
                }
            });
        }
        if offered.human || offered.vehicle {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = space::XS;
                if offered.human {
                    let on = state.cam_settings.human_detection(id) == Some(true);
                    let busy = state
                        .cam_settings
                        .busy(id, CameraSettingKey::HumanDetection);
                    if toggle_chip(ui, i18n::detection_human(), on, !busy).clicked() {
                        out.push(Msg::CamSettings(CamSettingsMsg::Set(
                            id.clone(),
                            CameraSettingKey::HumanDetection,
                            CameraSettingValue::Switch(!on),
                        )));
                    }
                }
                if offered.vehicle {
                    let on = state.cam_settings.vehicle_detection(id) == Some(true);
                    let busy = state
                        .cam_settings
                        .busy(id, CameraSettingKey::VehicleDetection);
                    if toggle_chip(ui, i18n::detection_vehicle(), on, !busy).clicked() {
                        out.push(Msg::CamSettings(CamSettingsMsg::Set(
                            id.clone(),
                            CameraSettingKey::VehicleDetection,
                            CameraSettingValue::Switch(!on),
                        )));
                    }
                }
            });
        }
    }

    if !offered.night_vision.is_empty() {
        if offered.has_detection() {
            ui.separator();
        }
        ui.label(
            RichText::new(i18n::night_vision_group())
                .size(text::CAPTION)
                .color(p.text_muted)
                .strong(),
        );
        let active = state.cam_settings.night_vision(id);
        let busy = state.cam_settings.busy(id, CameraSettingKey::NightVision);
        if let Some(chosen) = segmented_modes(ui, &offered.night_vision, active, !busy) {
            out.push(Msg::CamSettings(CamSettingsMsg::Set(
                id.clone(),
                CameraSettingKey::NightVision,
                CameraSettingValue::NightVision(chosen),
            )));
        }
    }

    if offered.defence_mode {
        if offered.has_detection() || !offered.night_vision.is_empty() {
            ui.separator();
        }
        ui.label(
            RichText::new(i18n::defence_schedule_title())
                .size(text::CAPTION)
                .color(p.text_muted)
                .strong(),
        );
        let active = state.cam_settings.defence_mode(id);
        let busy = state.cam_settings.busy(id, CameraSettingKey::DefenceMode);
        let modes = camdeck_core::caps::DefenceMode::ALL;
        if let Some(chosen) = segmented_modes_defence(ui, &modes, active, !busy) {
            out.push(Msg::CamSettings(CamSettingsMsg::Set(
                id.clone(),
                CameraSettingKey::DefenceMode,
                CameraSettingValue::DefenceMode(chosen),
            )));
        }
        // Read-only note if schedule edit not supported
        ui.add_space(space::XS);
        ui.label(
            RichText::new(i18n::defence_schedule_readonly())
                .size(text::CAPTION)
                .color(p.text_faint),
        );
    }

    out
}

fn toggle_chip(ui: &mut egui::Ui, label: &str, active: bool, enabled: bool) -> egui::Response {
    let p = theme::palette();
    let (fill, fg, stroke) = if active {
        (p.accent_fill, p.on_accent, Stroke::NONE)
    } else {
        (p.bg_hover, p.text, Stroke::new(1.0, p.border))
    };
    let btn = egui::Button::new(RichText::new(label).size(text::CAPTION).color(fg))
        .fill(fill)
        .stroke(stroke)
        .corner_radius(CornerRadius::same(radius::MD))
        .min_size(egui::vec2(0.0, 26.0));
    let resp = ui.add_enabled(enabled, btn);
    theme::paint_focus_ring(ui, &resp, radius::MD);
    resp
}

fn segmented_modes(
    ui: &mut egui::Ui,
    modes: &[NightVisionMode],
    active: Option<NightVisionMode>,
    enabled: bool,
) -> Option<NightVisionMode> {
    let p = theme::palette();
    let mut picked = None;
    egui::Frame::new()
        .fill(p.bg_input)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(CornerRadius::same(radius::MD))
        .inner_margin(egui::Margin::same(2))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for &mode in modes {
                    let selected = active == Some(mode);
                    let (fill, fg) = if selected {
                        (p.accent_fill, p.on_accent)
                    } else {
                        (p.transparent, p.text_muted)
                    };
                    let btn = egui::Button::new(
                        RichText::new(i18n::night_vision_mode(mode))
                            .size(text::CAPTION)
                            .color(fg),
                    )
                    .fill(fill)
                    .stroke(Stroke::NONE)
                    .corner_radius(CornerRadius::same(radius::SM))
                    .min_size(egui::vec2(0.0, 24.0));
                    let resp = ui.add_enabled(enabled, btn);
                    theme::paint_focus_ring(ui, &resp, radius::SM);
                    if resp.clicked() && !selected {
                        picked = Some(mode);
                    }
                }
            });
        });
    picked
}

fn segmented_modes_defence(
    ui: &mut egui::Ui,
    modes: &[camdeck_core::caps::DefenceMode],
    active: Option<camdeck_core::caps::DefenceMode>,
    enabled: bool,
) -> Option<camdeck_core::caps::DefenceMode> {
    let p = theme::palette();
    let mut picked = None;
    egui::Frame::new()
        .fill(p.bg_input)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(CornerRadius::same(radius::MD))
        .inner_margin(egui::Margin::same(2))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for &mode in modes {
                    let selected = active == Some(mode);
                    let label = i18n::defence_mode_label(mode);
                    let (fill, fg) = if selected {
                        (p.accent_fill, p.on_accent)
                    } else {
                        (p.transparent, p.text_muted)
                    };
                    let btn = egui::Button::new(RichText::new(label).size(text::CAPTION).color(fg))
                        .fill(fill)
                        .stroke(Stroke::NONE)
                        .corner_radius(CornerRadius::same(radius::SM))
                        .min_size(egui::vec2(0.0, 24.0));
                    let resp = ui.add_enabled(enabled, btn);
                    theme::paint_focus_ring(ui, &resp, radius::SM);
                    if resp.clicked() && !selected {
                        picked = Some(mode);
                    }
                }
            });
        });
    picked
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use camdeck_config::model::{CameraConfig, Config, Layout};
    use camdeck_config::paths::DataDir;
    use camdeck_core::ids::{PresetKey, ProviderId};

    use super::*;
    use crate::i18n::Lang;
    use crate::ui::theme::ThemeMode;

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

    #[test]
    fn detection_and_night_vision_render_in_both_themes_and_languages() {
        let id = DeviceId::lan("cam-1");
        let dir = DataDir::resolve(Some(r"E:\unused".into()), Path::new(r"E:\unused"));
        let mut cfg = Config::default();
        cfg.camera.push(CameraConfig::new(
            id.clone(),
            "Front",
            ProviderId::lan(),
            PresetKey::new("generic"),
            "192.0.2.10",
        ));
        let mut st = AppState::new(&dir, &cfg, Layout::default());
        st.cam_settings.update(CamSettingsMsg::Read(
            id.clone(),
            CameraSettingKey::DetectionSensitivity,
            Some(CameraSettingValue::Sensitivity(4)),
        ));
        st.cam_settings.update(CamSettingsMsg::Read(
            id.clone(),
            CameraSettingKey::HumanDetection,
            Some(CameraSettingValue::Switch(true)),
        ));
        st.cam_settings.update(CamSettingsMsg::Read(
            id.clone(),
            CameraSettingKey::NightVision,
            Some(CameraSettingValue::NightVision(NightVisionMode::Smart)),
        ));
        let offered = OfferedSettings {
            sensitivity: true,
            human: true,
            vehicle: false,
            night_vision: vec![
                NightVisionMode::Smart,
                NightVisionMode::Color,
                NightVisionMode::Ir,
            ],
            defence_mode: false,
        };

        let ctx = egui::Context::default();
        theme::install(&ctx);
        for lang in [Lang::Vi, Lang::En] {
            i18n::set_lang(lang);
            for mode in [ThemeMode::Dark, ThemeMode::Light] {
                theme::set_mode(mode);
                theme::run_headless(&ctx, egui::RawInput::default(), |ui| {
                    let msgs = show_settings(ui, &st, &id, &offered);
                    assert!(msgs.is_empty());
                });
            }
        }
        i18n::set_lang(Lang::Vi);
        theme::set_mode(ThemeMode::Dark);
    }

    #[test]
    fn defence_mode_renders_when_offered() {
        let id = DeviceId::lan("cam-1");
        let dir = DataDir::resolve(Some(r"E:\unused".into()), Path::new(r"E:\unused"));
        let mut cfg = Config::default();
        cfg.camera.push(CameraConfig::new(
            id.clone(),
            "Front",
            ProviderId::lan(),
            PresetKey::new("generic"),
            "192.0.2.10",
        ));
        let mut st = AppState::new(&dir, &cfg, Layout::default());
        st.cam_settings.update(CamSettingsMsg::Read(
            id.clone(),
            CameraSettingKey::DefenceMode,
            Some(CameraSettingValue::DefenceMode(
                camdeck_core::caps::DefenceMode::Off,
            )),
        ));
        let offered = OfferedSettings {
            sensitivity: false,
            human: false,
            vehicle: false,
            night_vision: vec![],
            defence_mode: true,
        };

        let ctx = egui::Context::default();
        theme::install(&ctx);
        for lang in [Lang::Vi, Lang::En] {
            i18n::set_lang(lang);
            for mode in [ThemeMode::Dark, ThemeMode::Light] {
                theme::set_mode(mode);
                theme::run_headless(&ctx, egui::RawInput::default(), |ui| {
                    let msgs = show_settings(ui, &st, &id, &offered);
                    assert!(msgs.is_empty());
                });
            }
        }
        i18n::set_lang(Lang::Vi);
        theme::set_mode(ThemeMode::Dark);
    }
}
