//! Settings > Notifications: general switches, Do Not Disturb, event kinds and cameras.

use eframe::egui::{self, RichText};

use camdeck_config::model::{AudioSensitivity, DndSchedule, NotificationConfig, StartupNotify};
use camdeck_core::caps::EventKind;
use camdeck_core::ids::DeviceId;

use crate::camera_label::camera_labels_for;
use crate::i18n::{self, Key};
use crate::state::{AppState, Msg, SpeechStatus};
use crate::ui::theme::{self, StatusTone, space, text};

/// One hour:minute picker of the Do Not Disturb range, inside the right-aligned control slot of
/// [`theme::settings_row`]. Each field is named for assistive technology, such as "Quiet hours
/// start, hour". The slot lays widgets out right to left, so they are added minute first.
/// Returns true when a value changed.
pub(super) fn time_picker(ui: &mut egui::Ui, label: &str, time: &mut (u8, u8)) -> bool {
    let mut changed = false;
    let mut field = |ui: &mut egui::Ui, v: &mut u8, max: u8, unit: Key| {
        let resp = theme::input::drag_value(
            ui,
            egui::DragValue::new(v)
                .range(0..=max)
                .custom_formatter(|n, _| format!("{:02}", n.round() as u8)),
        );
        let name = format!("{label}, {}", i18n::t(unit));
        ui.ctx()
            .accesskit_node_builder(resp.id, |node| node.set_label(name));
        changed |= resp.changed();
    };
    field(ui, &mut time.1, 59, Key::SettingsNotificationsMinute);
    ui.label(":");
    field(ui, &mut time.0, 23, Key::SettingsNotificationsHour);
    changed
}

/// The two rows of the Do Not Disturb range: when quiet hours start and when they end. Returns
/// true when a value changed.
pub(super) fn dnd_range_rows(
    ui: &mut egui::Ui,
    dnd: &mut camdeck_config::model::DndSchedule,
) -> bool {
    let start = i18n::t(Key::SettingsNotificationsDndStart);
    let end = i18n::t(Key::SettingsNotificationsDndEnd);
    let mut changed = false;
    theme::settings_row(ui, start, None, |ui| {
        changed |= time_picker(ui, start, &mut dnd.start);
    });
    theme::settings_divider(ui);
    theme::settings_row(ui, end, None, |ui| {
        changed |= time_picker(ui, end, &mut dnd.end);
    });
    changed
}

/// The event kinds of Settings > Notifications, in their groups (ui-dna §3.7: grouped rows).
/// Every [`EventKind::KNOWN`] kind and `Other` sits in exactly one group.
pub(crate) fn notification_kind_groups() -> [(Key, Vec<EventKind>); 4] {
    use EventKind as K;
    [
        (
            Key::SettingsNotificationsGroupPeople,
            vec![
                K::Motion,
                K::Person,
                K::Vehicle,
                K::Pet,
                K::Face,
                K::LineCrossing,
                K::Intrusion,
                K::Pir,
            ],
        ),
        (
            Key::SettingsNotificationsGroupSound,
            vec![K::Sound, K::Speech, K::BabyCry, K::Doorbell, K::DoorContact],
        ),
        (
            Key::SettingsNotificationsGroupSafety,
            vec![K::Emergency, K::Smoke, K::Gas, K::WaterLeak, K::Tamper],
        ),
        (
            Key::SettingsNotificationsGroupSystem,
            vec![
                K::SceneChange,
                K::VideoLoss,
                K::LowBattery,
                K::Storage,
                K::Offline,
                K::Online,
                K::Privacy,
                K::Defence,
                K::Other("".into()),
            ],
        ),
    ]
}

/// A muted one-line explanation under a section heading.
pub(super) fn section_hint(ui: &mut egui::Ui, hint: &str) {
    ui.label(
        RichText::new(hint)
            .font(theme::font(text::BODY_SM))
            .color(theme::palette().text_muted),
    );
    ui.add_space(space::XS);
}

/// Settings > Notifications: General (on/off, Do Not Disturb, At startup), one card per group
/// of event kinds, then the per-camera switches. While notifications are off the rest is shown
/// but disabled, with a line saying why (UX-51).
pub(super) fn notifications_section(ui: &mut egui::Ui, state: &AppState, msgs: &mut Vec<Msg>) {
    let mut notif_cfg = state.settings.notifications.clone();
    let mut notif_changed = false;

    theme::section_heading(ui, i18n::t(Key::SettingsNotificationsGeneral));
    theme::settings_group(ui, |ui| {
        notif_changed |= theme::toggle_row(
            ui,
            i18n::t(Key::SettingsNotificationsEnabled),
            Some(i18n::t(Key::SettingsNotificationsEnabledHint)),
            &mut notif_cfg.enabled,
        )
        .changed();
        if !notif_cfg.enabled {
            section_hint(ui, i18n::t(Key::SettingsNotificationsOffReason));
        }
        ui.add_enabled_ui(notif_cfg.enabled, |ui| {
            theme::settings_divider(ui);
            notif_changed |= dnd_rows(ui, &mut notif_cfg);
            theme::settings_divider(ui);
            notif_changed |= at_startup_row(ui, &mut notif_cfg);
        });
    });

    ui.add_enabled_ui(notif_cfg.enabled, |ui| {
        ui.add_space(space::MD);
        notif_changed |= kinds_section(ui, &mut notif_cfg);
        notif_changed |= cameras_section(ui, state, &mut notif_cfg);
        if state.preview {
            speech_section(ui, state, msgs);
        }
    });

    if notif_changed {
        msgs.push(Msg::SetNotificationConfig(notif_cfg));
    }
}

fn speech_section(ui: &mut egui::Ui, state: &AppState, msgs: &mut Vec<Msg>) {
    if state.cameras.is_empty() {
        return;
    }
    ui.add_space(space::MD);
    theme::section_heading(ui, i18n::speech_status::title());
    section_hint(ui, i18n::speech_status::hint());
    theme::settings_group(ui, |ui| {
        for cam in &state.cameras {
            let mut value = state.settings.audio.camera(&cam.id);
            let label = i18n::speech_status::camera_label(&cam.name);
            let mut changed = theme::toggle_row(
                ui,
                &label,
                Some(i18n::speech_status::hint()),
                &mut value.speech,
            )
            .changed();
            if value.speech {
                speech_status_line(ui, state, &cam.id, &cam.name);
                theme::settings_divider(ui);
                ui.horizontal(|ui| {
                    ui.label(i18n::speech_status::sensitivity());
                    for (sensitivity, label) in [
                        (AudioSensitivity::High, i18n::speech_status::high()),
                        (AudioSensitivity::Normal, i18n::speech_status::normal()),
                        (AudioSensitivity::Low, i18n::speech_status::low()),
                    ] {
                        if ui
                            .selectable_label(value.sensitivity == sensitivity, label)
                            .clicked()
                        {
                            value.sensitivity = sensitivity;
                            changed = true;
                        }
                    }
                });
                theme::settings_divider(ui);
                ui.horizontal(|ui| {
                    let cooldown = i18n::speech_status::cooldown_seconds();
                    ui.label(cooldown);
                    let response = ui.add(
                        egui::DragValue::new(&mut value.cooldown_s)
                            .range(10..=600)
                            .speed(10),
                    );
                    response.widget_info(|| {
                        let label = format!("{}, {cooldown}", cam.name);
                        egui::WidgetInfo::labeled(egui::Role::SpinButton, true, label)
                    });
                    changed |= response.changed();
                });
            }
            if changed {
                msgs.push(Msg::SetCameraAudio(cam.id.clone(), value));
            }
        }
    });
}

/// What the analyzer does with an opted-in camera now, or why it does not analyse it.
fn speech_status_line(ui: &mut egui::Ui, state: &AppState, id: &DeviceId, name: &str) {
    let status = state.speech_status(id, state.tiles.get(id));
    let tone = match status {
        SpeechStatus::Listening | SpeechStatus::Speech | SpeechStatus::Cooldown => StatusTone::Good,
        SpeechStatus::Off | SpeechStatus::NotStreaming => StatusTone::Idle,
        _ => StatusTone::Warn,
    };
    let detail = i18n::speech_status::detail(status);
    ui.horizontal_wrapped(|ui| {
        theme::status_dot(ui, tone);
        let line = format!("{}. {detail}", i18n::speech_status::label(status));
        let resp = ui.label(
            RichText::new(line)
                .font(theme::font(text::BODY_SM))
                .color(theme::palette().text_muted),
        );
        // Several cameras have a line like this, so its name says which one it is.
        let label = format!("{name}, {}. {detail}", i18n::speech_status::titled(status));
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &label));
    });
}

/// The Do Not Disturb switch and, while it is on, the start and end time rows.
fn dnd_rows(ui: &mut egui::Ui, cfg: &mut NotificationConfig) -> bool {
    let mut changed = false;
    let mut dnd_enabled = cfg.dnd.is_some();
    if theme::toggle_row(
        ui,
        i18n::t(Key::SettingsNotificationsDnd),
        Some(i18n::t(Key::SettingsNotificationsDndHint)),
        &mut dnd_enabled,
    )
    .changed()
    {
        cfg.dnd = dnd_enabled.then_some(DndSchedule {
            start: (22, 0),
            end: (7, 0),
        });
        changed = true;
    }
    if let Some(dnd) = &mut cfg.dnd {
        theme::settings_divider(ui);
        changed |= dnd_range_rows(ui, dnd);
    }
    changed
}

/// The "At startup" choice: a summary of what happened meanwhile, or nothing.
fn at_startup_row(ui: &mut egui::Ui, cfg: &mut NotificationConfig) -> bool {
    let summary = i18n::t(Key::SettingsNotificationsAtStartupSummary);
    let nothing = i18n::t(Key::SettingsNotificationsAtStartupNothing);
    let opts = [
        (StartupNotify::Summary, None, summary),
        (StartupNotify::Nothing, None, nothing),
    ];
    let w = theme::segmented_width(ui, &[(None, summary), (None, nothing)]);
    let picked = theme::settings_row_fit(
        ui,
        i18n::t(Key::SettingsNotificationsAtStartup),
        Some(i18n::t(Key::SettingsNotificationsAtStartupHint)),
        w,
        |ui, _| {
            theme::segmented_control_named(
                ui,
                "camdeck.settings.notif_startup",
                i18n::t(Key::SettingsNotificationsAtStartup),
                Some(cfg.at_startup),
                &opts,
            )
        },
    );
    match picked {
        Some(mode) if mode != cfg.at_startup => {
            cfg.at_startup = mode;
            true
        }
        _ => false,
    }
}

/// One card per group of event kinds, each kind a switch.
fn kinds_section(ui: &mut egui::Ui, cfg: &mut NotificationConfig) -> bool {
    let mut changed = false;
    theme::section_heading(ui, i18n::t(Key::SettingsNotificationsKinds));
    section_hint(ui, i18n::t(Key::SettingsNotificationsKindsHint));
    for (gi, (group, kinds)) in notification_kind_groups().iter().enumerate() {
        if gi > 0 {
            ui.add_space(space::SM);
        }
        ui.label(
            RichText::new(i18n::t(*group))
                .font(theme::font(text::BODY_SM))
                .color(theme::palette().text_muted)
                .strong(),
        );
        ui.add_space(space::XS);
        theme::settings_group(ui, |ui| {
            let mut rendered = false;
            for kind in kinds {
                if matches!(kind, EventKind::Speech) {
                    continue;
                }
                if rendered {
                    theme::settings_divider(ui);
                }
                rendered = true;
                let key = kind.filter_key();
                let mut enabled = cfg.kind_enabled(key);
                if theme::toggle_row(
                    ui,
                    i18n::event_kind_label(kind),
                    Some(i18n::event_kind_desc(kind)),
                    &mut enabled,
                )
                .changed()
                {
                    cfg.set_kind_enabled(key, enabled);
                    changed = true;
                }
            }
        });
    }
    changed
}

/// The per-camera switches. Nothing is drawn while there are no cameras.
fn cameras_section(ui: &mut egui::Ui, state: &AppState, cfg: &mut NotificationConfig) -> bool {
    let mut changed = false;
    if state.cameras.is_empty() {
        return changed;
    }
    ui.add_space(space::MD);
    theme::section_heading(ui, i18n::t(Key::SettingsNotificationsCameras));
    section_hint(ui, i18n::t(Key::SettingsNotificationsCamerasHint));
    // Two cameras may share a name; the shared helper tells them apart.
    let cam_ids: Vec<_> = state.cameras.iter().map(|c| c.id.clone()).collect();
    let cam_labels = camera_labels_for(state, &cam_ids);
    theme::settings_group(ui, |ui| {
        for (idx, (cam, name)) in state.cameras.iter().zip(&cam_labels).enumerate() {
            if idx > 0 {
                theme::settings_divider(ui);
            }
            let id = cam.id.as_str();
            let mut enabled = cfg.cameras.get(id).copied().unwrap_or(true);
            if theme::toggle_row(ui, name, None, &mut enabled).changed() {
                cfg.cameras.insert(id.to_string(), enabled);
                changed = true;
            }
        }
    });
    changed
}
