//! Thin UI for the per-camera scheduled PTZ preset editor.
//!
//! All state, validation and config conversion live in [`crate::preset_schedule::ScheduleEditorState`].

use eframe::egui::{self, Align, CornerRadius, Layout, RichText, Stroke};

use camdeck_config::model::Weekday;
use camdeck_core::ids::DeviceId;

use super::icons::{self, Icon};
use super::ptz::resolve_preset_name;
use super::theme::{self, DialogAction, radius, space, text};
use crate::i18n::{self, Key};
use crate::preset_schedule::{ScheduleEditorState, resolve_preset_id};
use crate::state::{AppState, Msg};

const DAY_BTN_W: f32 = 28.0;
const DAY_BTN_H: f32 = 24.0;
const REMOVE_ICON: f32 = 24.0;
/// Upper bound of the preset field. Above the valid 255 so a bad number can be typed and flagged.
const PRESET_INPUT_MAX: u16 = 999;

/// Renders the scrollable body of the Preset Schedule modal.
pub fn show_body(
    ui: &mut egui::Ui,
    state: &AppState,
    device: &DeviceId,
    mem: &mut ScheduleEditorState,
) {
    let p = theme::palette();
    ui.label(
        RichText::new(state.display_name(device))
            .font(theme::font(text::BODY))
            .color(p.text)
            .strong(),
    );
    ui.add_space(space::SM);

    theme::settings_group(ui, |ui| {
        theme::toggle_row(
            ui,
            i18n::t(Key::PresetScheduleEnable),
            Some(i18n::t(Key::PresetScheduleHint)),
            &mut mem.enabled,
        );
    });
    ui.add_space(space::MD);

    let presets = state.presets.get(device).map(Vec::as_slice);
    let user_names = state.preset_names_for(device);

    if mem.rows.is_empty() {
        ui.label(
            RichText::new(i18n::t(Key::PresetScheduleEmpty))
                .size(text::BODY)
                .color(p.text_muted),
        );
        ui.add_space(space::SM);
    } else {
        let mut remove_idx = None;
        for (idx, row) in mem.rows.iter_mut().enumerate() {
            ui.push_id(("preset_schedule_row", idx), |ui| {
                egui::Frame::new()
                    .fill(p.bg_card)
                    .stroke(Stroke::new(1.0, p.border))
                    .corner_radius(CornerRadius::same(radius::MD))
                    .inner_margin(egui::Margin::symmetric(space::SM as i8, space::SM as i8))
                    .show(ui, |ui| {
                        let time_ok = row.parsed_time().is_some();
                        ui.horizontal(|ui| {
                            let row_label = i18n::t(Key::PresetScheduleRowEnabled);
                            let check = ui.checkbox(&mut row.enabled, "").on_hover_text(row_label);
                            let enabled_now = row.enabled;
                            check.widget_info(|| {
                                egui::WidgetInfo::selected(
                                    egui::Role::CheckBox,
                                    true,
                                    enabled_now,
                                    row_label,
                                )
                            });

                            ui.label(
                                RichText::new(i18n::t(Key::PresetScheduleTime))
                                    .size(text::CAPTION)
                                    .color(p.text_muted),
                            );
                            let edit = ui.add(
                                egui::TextEdit::singleline(&mut row.time_text)
                                    .hint_text("07:00")
                                    .desired_width(58.0),
                            );
                            if idx == 0 {
                                theme::focus_if(ui, &edit, std::mem::take(&mut mem.focus_first));
                            }
                            if !time_ok {
                                ui.painter().rect_stroke(
                                    edit.rect,
                                    CornerRadius::same(radius::SM),
                                    Stroke::new(1.0, p.danger),
                                    egui::StrokeKind::Inside,
                                );
                            }

                            ui.add_space(space::XS);
                            ui.label(
                                RichText::new(i18n::t(Key::PresetSchedulePreset))
                                    .size(text::CAPTION)
                                    .color(p.text_muted),
                            );
                            // Wider than the valid range on purpose: an out-of-range number stays
                            // visible and is flagged below instead of being clamped silently.
                            let preset_resp = ui.add(
                                egui::DragValue::new(&mut row.preset)
                                    .range(0..=PRESET_INPUT_MAX)
                                    .prefix("#"),
                            );
                            let preset_ok = row.preset_in_range();
                            if !preset_ok {
                                ui.painter().rect_stroke(
                                    preset_resp.rect,
                                    CornerRadius::same(radius::SM),
                                    Stroke::new(1.0, p.danger),
                                    egui::StrokeKind::Inside,
                                );
                            }

                            if let Some(list) = presets.filter(|_| preset_ok) {
                                let resolved = resolve_preset_id(list, row.preset);
                                if let Some((pos, preset)) = resolved.and_then(|resolved| {
                                    list.iter().enumerate().find(|(_, pr)| pr.id == resolved)
                                }) {
                                    let label = resolve_preset_name(pos, preset, user_names);
                                    let max_w =
                                        (ui.available_width() - REMOVE_ICON - space::SM).max(0.0);
                                    if max_w > 16.0 {
                                        ui.scope(|ui| {
                                            ui.set_max_width(max_w);
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(label)
                                                        .size(text::CAPTION)
                                                        .color(p.text_muted),
                                                )
                                                .truncate(),
                                            );
                                        });
                                    }
                                }
                            }

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if icons::button_sized(
                                    ui,
                                    Icon::Trash,
                                    i18n::t(Key::PresetScheduleRemove),
                                    true,
                                    false,
                                    REMOVE_ICON,
                                )
                                .clicked()
                                {
                                    remove_idx = Some(idx);
                                }
                            });
                        });

                        ui.add_space(space::XS);
                        // Wrapped so the seven buttons drop to a second line instead of sticking
                        // out of the card when the modal is at its narrowest.
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            ui.label(
                                RichText::new(i18n::t(Key::PresetScheduleDays))
                                    .size(text::CAPTION)
                                    .color(p.text_muted),
                            );
                            for (day_i, &wd) in Weekday::ALL.iter().enumerate() {
                                let on = row.days[day_i];
                                let (fill, fg, stroke) = if on {
                                    (p.accent_fill, p.on_accent, Stroke::NONE)
                                } else {
                                    (p.bg_input, p.text_muted, Stroke::new(1.0, p.border))
                                };
                                let btn = egui::Button::new(
                                    RichText::new(i18n::weekday_short(wd))
                                        .size(text::CAPTION)
                                        .color(fg),
                                )
                                .fill(fill)
                                .stroke(stroke)
                                .corner_radius(CornerRadius::same(radius::SM))
                                .min_size(egui::vec2(DAY_BTN_W, DAY_BTN_H));
                                let resp = ui.add(btn).on_hover_text(i18n::weekday_full(wd));
                                let day_name = i18n::weekday_full(wd);
                                resp.widget_info(|| {
                                    egui::WidgetInfo::selected(
                                        egui::Role::Button,
                                        true,
                                        on,
                                        day_name,
                                    )
                                });
                                theme::paint_focus_ring(ui, &resp, radius::SM);
                                if resp.clicked() {
                                    row.days[day_i] = !row.days[day_i];
                                }
                            }
                        });

                        if !time_ok {
                            ui.add_space(2.0);
                            ui.label(
                                RichText::new(i18n::t(Key::PresetScheduleInvalidTime))
                                    .size(text::CAPTION)
                                    .color(p.danger),
                            );
                        }
                        if !row.preset_in_range() {
                            ui.add_space(2.0);
                            ui.label(
                                RichText::new(i18n::t(Key::PresetScheduleInvalidPreset))
                                    .size(text::CAPTION)
                                    .color(p.danger),
                            );
                        }
                        if !row.has_any_day() {
                            ui.add_space(2.0);
                            ui.label(
                                RichText::new(i18n::t(Key::PresetScheduleNoDays))
                                    .size(text::CAPTION)
                                    .color(p.danger),
                            );
                        }
                    });
            });
            ui.add_space(space::XS);
        }
        if let Some(i) = remove_idx {
            mem.remove_row(i);
        }
    }

    ui.add_space(space::XS);
    let add_label = format!("+ {}", i18n::t(Key::PresetScheduleAdd));
    if theme::add_button(ui, theme::ButtonKind::Secondary, &add_label, true).clicked() {
        mem.add_row();
    }
}

/// Renders the modal footer (Cancel / Save).
pub fn show_footer(
    ui: &mut egui::Ui,
    device: &DeviceId,
    mem: &mut ScheduleEditorState,
) -> Vec<Msg> {
    let mut msgs = Vec::new();
    let can_save = mem.can_save();
    let actions = [
        DialogAction::ghost(i18n::cancel()),
        DialogAction::primary(i18n::t(Key::Save)).enabled(can_save),
    ];
    match theme::dialog_actions(ui, &actions) {
        Some(0) => {
            mem.clear();
            msgs.push(Msg::CloseDialog);
        }
        Some(1) if can_save => {
            if let Some(schedule) = mem.to_schedule() {
                msgs.push(Msg::SavePresetSchedule {
                    device: device.clone(),
                    schedule,
                });
                mem.clear();
            }
        }
        _ => {}
    }
    msgs
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use camdeck_config::model::{CameraConfig, Config, Layout};
    use camdeck_config::paths::DataDir;
    use camdeck_core::ids::{PresetKey, ProviderId};

    use super::*;

    /// Body width inside the narrowest modal: 420 minus the window margin, the body padding and
    /// the vertical scroll bar.
    const MIN_BODY_W: f32 = 330.0;

    fn test_state(id: &DeviceId) -> AppState {
        let dir = DataDir::resolve(Some(r"E:\unused".into()), Path::new(r"E:\unused"));
        let mut cfg = Config::default();
        cfg.camera.push(CameraConfig::new(
            id.clone(),
            "Front gate",
            ProviderId::lan(),
            PresetKey::new("ezviz-h8c"),
            "192.0.2.10",
        ));
        AppState::new(&dir, &cfg, Layout::default())
    }

    /// Puts the process-wide language back when the test ends, also when an assertion panics.
    struct RestoreLang(i18n::Lang);

    impl Drop for RestoreLang {
        fn drop(&mut self) {
            i18n::set_lang(self.0);
        }
    }

    #[test]
    fn preset_schedule_editor_renders_headlessly() {
        let _restore = RestoreLang(i18n::current());
        let id = DeviceId::lan("cam1");
        let state = test_state(&id);
        let mut mem = ScheduleEditorState::default();
        mem.load(id.clone(), &state.preset_schedule_for(&id));
        mem.add_row();

        let ctx = egui::Context::default();
        theme::install(&ctx);
        for lang in [i18n::Lang::En, i18n::Lang::Vi] {
            i18n::set_lang(lang);
            let mut used = 0.0_f32;
            theme::run_headless(&ctx, egui::RawInput::default(), |ui| {
                used = ui
                    .scope(|ui| {
                        ui.set_max_width(MIN_BODY_W);
                        show_body(ui, &state, &id, &mut mem);
                    })
                    .response
                    .rect
                    .width();
                let _ = show_footer(ui, &id, &mut mem);
            });
            // Nothing may stick out of the body at the narrowest modal (420 px).
            assert!(used <= MIN_BODY_W + 0.5, "{lang:?}: body is {used} px wide");
        }
        assert_eq!(mem.rows.len(), 1);
    }
}
