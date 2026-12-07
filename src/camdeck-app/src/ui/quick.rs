//! UI: the quick controls row, compact Detection group, and Night vision segmented control
//! inside a tile's More menu.
//!
//! Brand-agnostic: renders only the controls and settings flagged by the camera's
//! capabilities. Every colour comes from `ui/theme.rs` and every label from `i18n`.

use eframe::egui::{self, RichText};

use camdeck_core::caps::{
    CameraSettingKey, CameraSettingValue, QuickControl, SENSITIVITY_MAX, SENSITIVITY_MIN,
};
use camdeck_core::ids::DeviceId;

use super::audio::OfferedSettings;
use super::icons::{self, Icon};
use super::menu;
use super::theme::{self, space, text};
use crate::cam_settings::CamSettingsMsg;
use crate::i18n;
use crate::quick::{QuickMsg, QuickState};
use crate::state::{AppState, Msg};

/// Quick controls per row of the More menu.
const QUICK_COLUMNS: usize = 4;

/// Side of the sensitivity stepper's minus and plus buttons (ui-dna 3.8: at least 28 px).
const STEPPER_BUTTON: f32 = 28.0;
/// Width of the "n/6" read-out between the stepper buttons.
const STEPPER_VALUE_W: f32 = 30.0;

/// The icon of quick control `c`, in the More menu and on a pinned hover-bar button.
pub fn icon(c: QuickControl) -> Icon {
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
    show_grid(ui, state, id, offered, &mut Vec::new())
}

/// [`show`], also collecting the rect of every control button (in order) into `buttons`.
fn show_grid(
    ui: &mut egui::Ui,
    state: &AppState,
    id: &DeviceId,
    offered: &[QuickControl],
    buttons: &mut Vec<egui::Rect>,
) -> Vec<Msg> {
    let mut out = Vec::new();
    let p = theme::palette();
    // A grid of equal cells: any number of controls wraps inside the fixed menu width.
    let gap = space::XS;
    let cell = ((ui.available_width() - gap * (QUICK_COLUMNS as f32 - 1.0)) / QUICK_COLUMNS as f32)
        .floor();
    // Every cell is the same fixed size and every row is laid out from the top, so the icons
    // sit on one line (a centred row placed taller cells at different heights).
    let cell_h = theme::size::ICON_BUTTON + ui.spacing().item_spacing.y + text::CAPTION + 6.0;
    for row in offered.chunks(QUICK_COLUMNS) {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for &c in row {
                let (label, tip) = i18n::quick_control(c);
                let on = state.quick.get(id, c) == Some(true);
                let layout = egui::Layout::top_down(egui::Align::Center);
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(cell, cell_h), egui::Sense::hover());
                ui.scope_builder(egui::UiBuilder::new().max_rect(rect).layout(layout), |ui| {
                    let resp = icons::button(ui, icon(c), tip, true, on);
                    buttons.push(resp.rect);
                    if resp.clicked() {
                        out.push(toggle(&state.quick, id, c));
                    }
                    ui.add(
                        egui::Label::new(
                            RichText::new(label).size(text::CAPTION).color(p.text_muted),
                        )
                        .truncate(),
                    );
                });
            }
        });
    }
    // Set while this camera's siren confirm shows, so the focus moves to Cancel only as it opens.
    let shown_id = egui::Id::unique(("camdeck.quick.siren_confirm_shown", id));
    if state.quick.confirm_siren.as_ref() == Some(id) {
        menu::inset_separator(ui);
        ui.label(RichText::new(i18n::siren_confirm()).color(p.text));
        ui.horizontal(|ui| {
            // Cancel on the left, the dangerous action on the right (ui-dna 3.3).
            let kind = theme::ButtonKind::Secondary;
            let cancel = theme::add_button(ui, kind, i18n::cancel(), true);
            // The confirm takes the focus as it opens, on the safe choice: a keyboard user who
            // pressed a pinned Siren lands here, and Enter does not start the siren.
            let opening = ui.ctx().data_mut(|d| {
                let was = d.get_temp::<bool>(shown_id).unwrap_or(false);
                d.insert_temp(shown_id, true);
                !was
            });
            if opening {
                cancel.request_focus();
            }
            if cancel.clicked() {
                out.push(Msg::Quick(QuickMsg::CancelSiren));
            }
            let kind = theme::ButtonKind::DangerSolid;
            if theme::add_button(ui, kind, i18n::siren_start(), true).clicked() {
                out.push(Msg::Quick(QuickMsg::ConfirmSiren));
            }
        });
    } else {
        ui.ctx().data_mut(|d| d.remove::<bool>(shown_id));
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
        menu::heading(ui, i18n::detection_group());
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
                // Pushed to the right edge by a spacer, but created left to right so Tab
                // visits minus before plus.
                let stepper_w = STEPPER_BUTTON * 2.0 + STEPPER_VALUE_W + space::SM * 2.0;
                ui.add_space((ui.available_width() - stepper_w).max(0.0));
                let val = cur.unwrap_or(3);
                let can_dec = !busy && cur.is_some_and(|v| v > SENSITIVITY_MIN);
                let can_inc = !busy && cur.is_some_and(|v| v < SENSITIVITY_MAX);
                let side = STEPPER_BUTTON;
                let name = i18n::detection_sensitivity_down();
                if icons::button_sized(ui, Icon::Minus, name, can_dec, false, side).clicked() {
                    out.push(Msg::CamSettings(CamSettingsMsg::Set(
                        id.clone(),
                        CameraSettingKey::DetectionSensitivity,
                        CameraSettingValue::Sensitivity(val.saturating_sub(1)),
                    )));
                }
                let text_val = cur.map_or_else(|| "–".to_string(), |v| format!("{v}/6"));
                ui.add_sized(
                    egui::vec2(STEPPER_VALUE_W, side),
                    egui::Label::new(
                        RichText::new(text_val)
                            .size(text::BODY)
                            .color(p.text)
                            .strong(),
                    ),
                );
                let name = i18n::detection_sensitivity_up();
                if icons::button_sized(ui, Icon::Plus, name, can_inc, false, side).clicked() {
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
            menu::inset_separator(ui);
        }
        menu::heading(ui, i18n::night_vision_group());
        let active = state.cam_settings.night_vision(id);
        let busy = state.cam_settings.busy(id, CameraSettingKey::NightVision);
        let items: Vec<_> = offered
            .night_vision
            .iter()
            .map(|&m| (m, i18n::night_vision_mode(m)))
            .collect();
        if let Some(chosen) = menu::segmented(ui, &items, active, !busy) {
            out.push(Msg::CamSettings(CamSettingsMsg::Set(
                id.clone(),
                CameraSettingKey::NightVision,
                CameraSettingValue::NightVision(chosen),
            )));
        }
    }

    if offered.defence_mode {
        if offered.has_detection() || !offered.night_vision.is_empty() {
            menu::inset_separator(ui);
        }
        menu::heading(ui, i18n::defence_schedule_title());
        let active = state.cam_settings.defence_mode(id);
        let busy = state.cam_settings.busy(id, CameraSettingKey::DefenceMode);
        let modes = camdeck_core::caps::DefenceMode::ALL;
        let items: Vec<_> = modes
            .iter()
            .map(|&m| (m, i18n::defence_mode_label(m)))
            .collect();
        if let Some(chosen) = menu::segmented(ui, &items, active, !busy) {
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

/// A Human/Vehicle chip: the shared pill chip (28 px, focus ring, selected state for assistive
/// tech) with a check mark while on, so the state is not carried by colour alone.
fn toggle_chip(ui: &mut egui::Ui, label: &str, active: bool, enabled: bool) -> egui::Response {
    let icon = active.then_some(Icon::Check);
    ui.add_enabled_ui(enabled, |ui| theme::chip(ui, icon, label, active))
        .inner
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use camdeck_config::model::{CameraConfig, Config, Layout};
    use camdeck_config::paths::DataDir;
    use camdeck_core::caps::NightVisionMode;
    use camdeck_core::ids::{PresetKey, ProviderId};

    use super::*;
    use crate::i18n::Lang;
    use crate::ui::theme::ThemeMode;

    #[test]
    fn quick_control_icons_in_a_row_share_one_top_edge() {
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
        let st = AppState::new(&dir, &cfg, Layout::default());
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut rects = Vec::new();
        theme::run_headless(&ctx, egui::RawInput::default(), |ui| {
            ui.set_width(menu::WIDTH);
            show_grid(ui, &st, &id, &QuickControl::ALL, &mut rects);
        });
        assert_eq!(rects.len(), QuickControl::ALL.len());
        for row in rects.chunks(QUICK_COLUMNS) {
            for r in row {
                assert!((r.top() - row[0].top()).abs() < 0.5, "{row:?}");
                assert!((r.height() - row[0].height()).abs() < 0.5, "{row:?}");
            }
            if row.len() > 2 {
                let step = row[1].center().x - row[0].center().x;
                for pair in row.windows(2) {
                    let d = pair[1].center().x - pair[0].center().x;
                    assert!((d - step).abs() < 1.0, "{row:?}");
                }
            }
        }
    }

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

    use eframe::egui::accesskit::{Role, Toggled};
    use egui_kittest::Harness;
    use egui_kittest::kittest::{NodeT, Queryable};

    const CAM: &str = "cam-1";

    fn state_with_settings(sensitivity: u8, human: bool) -> AppState {
        let id = DeviceId::lan(CAM);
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
            Some(CameraSettingValue::Sensitivity(sensitivity)),
        ));
        st.cam_settings.update(CamSettingsMsg::Read(
            id,
            CameraSettingKey::HumanDetection,
            Some(CameraSettingValue::Switch(human)),
        ));
        st
    }

    fn all_detection() -> OfferedSettings {
        OfferedSettings {
            sensitivity: true,
            human: true,
            vehicle: true,
            night_vision: vec![],
            defence_mode: false,
        }
    }

    fn harness_for(
        st: AppState,
        draw: impl FnMut(&mut egui::Ui, &mut AppState) + 'static,
    ) -> Harness<'static, AppState> {
        let mut h = Harness::builder()
            .with_size(egui::vec2(menu::WIDTH + 40.0, 200.0))
            .with_context_setup(|ctx| {
                i18n::install_fonts(ctx);
                theme::install(ctx);
            })
            .build_ui_state(draw, st);
        h.run();
        h
    }

    fn settings_harness(st: AppState) -> Harness<'static, AppState> {
        harness_for(st, |ui, st| {
            ui.set_width(menu::WIDTH);
            show_settings(ui, st, &DeviceId::lan(CAM), &all_detection());
        })
    }

    /// Accessible name of the focused button, if any.
    fn focused(h: &Harness<'_, AppState>) -> Option<String> {
        h.query_all_by_role(Role::Button)
            .find(|n| n.accesskit_node().is_focused())
            .and_then(|n| n.accesskit_node().label())
    }

    #[test]
    fn stepper_buttons_are_named_with_words_not_symbols() {
        i18n::set_lang(Lang::En);
        let h = settings_harness(state_with_settings(3, false));
        h.get_by_role_and_label(Role::Button, "Decrease sensitivity");
        h.get_by_role_and_label(Role::Button, "Increase sensitivity");
        assert!(h.query_by_label("+").is_none());
        assert!(h.query_by_label("\u{2212}").is_none());
    }

    #[test]
    fn stepper_tab_order_is_minus_then_plus() {
        i18n::set_lang(Lang::En);
        let mut h = settings_harness(state_with_settings(3, false));
        h.key_press(egui::Key::Tab);
        h.run();
        assert_eq!(focused(&h).as_deref(), Some("Decrease sensitivity"));
        h.key_press(egui::Key::Tab);
        h.run();
        assert_eq!(focused(&h).as_deref(), Some("Increase sensitivity"));
        let minus = h.get_by_label("Decrease sensitivity").rect();
        let plus = h.get_by_label("Increase sensitivity").rect();
        assert!(minus.right() <= plus.left(), "{minus:?} {plus:?}");
    }

    #[test]
    fn stepper_buttons_and_chips_are_at_least_28_px() {
        i18n::set_lang(Lang::En);
        let h = settings_harness(state_with_settings(3, true));
        for label in [
            "Decrease sensitivity",
            "Increase sensitivity",
            "Human",
            "Vehicle",
        ] {
            let r = h.get_by_role_and_label(Role::Button, label).rect();
            assert!(r.width() >= 28.0 && r.height() >= 28.0, "{label}: {r:?}");
        }
    }

    #[test]
    fn detection_chips_expose_the_selected_state() {
        i18n::set_lang(Lang::En);
        let h = settings_harness(state_with_settings(3, true));
        let human = h.get_by_role_and_label(Role::Button, "Human");
        assert_eq!(human.accesskit_node().toggled(), Some(Toggled::True));
        let vehicle = h.get_by_role_and_label(Role::Button, "Vehicle");
        assert_eq!(vehicle.accesskit_node().toggled(), Some(Toggled::False));
    }

    #[test]
    fn an_active_chip_differs_from_an_idle_one_by_more_than_colour() {
        i18n::set_lang(Lang::En);
        let on = settings_harness(state_with_settings(3, true));
        let off = settings_harness(state_with_settings(3, false));
        let width = |h: &Harness<'_, AppState>| {
            h.get_by_role_and_label(Role::Button, "Human")
                .rect()
                .width()
        };
        assert!(
            width(&on) > width(&off),
            "the active chip carries a check mark"
        );
    }

    #[test]
    fn siren_confirm_puts_cancel_left_of_the_danger_button() {
        i18n::set_lang(Lang::En);
        let mut st = state_with_settings(3, false);
        st.quick.confirm_siren = Some(DeviceId::lan(CAM));
        let h = harness_for(st, |ui, st| {
            ui.set_width(menu::WIDTH);
            show(ui, st, &DeviceId::lan(CAM), &[QuickControl::Siren]);
        });
        let cancel = h.get_by_role_and_label(Role::Button, "Cancel").rect();
        let start = h.get_by_role_and_label(Role::Button, "Sound").rect();
        assert!(cancel.right() <= start.left(), "{cancel:?} {start:?}");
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
